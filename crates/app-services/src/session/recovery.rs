//! Voltar a abrir, com a chave de recuperação, um caso que mais ninguém consegue abrir (ADR-015).
//!
//! A `app.db` está presa à máquina: numa máquina nova só chega a pasta dos casos. Por isso cada caso
//! leva, ao lado da sua base, a cópia da sua chave que só o código de recuperação abre.

use domain_identity::may_be_password;
use protocol::{CaseKeyRecipient, Id, Secret};
use serde::{Deserialize, Serialize};
use serde_json::json;
use storage_sqlite::{
    AppDb, CaseDb, CaseFileChange, NewCase, NewCaseCopy, Recipient, UserRecord, recovery_files,
};

use super::{
    Core, Work, action,
    cases::{
        RECOVERY_KEY_VERSION, access, case_error, change_error, custody_event, founders, recipient,
        with_key,
    },
    imports::parse_id,
};
use crate::{
    command::{
        CommandError, CommandErrorCode, MemberAccess, RecoverCaseInput, RecoverableCase,
        RecoverableCases,
    },
    keys,
};

/// O que fica ao lado da `case.db`. Não tem segredos: sem o código, a cópia não serve de nada.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct RecoveryCopy {
    pub recovery_version: RecoveryVersion,
    pub case_id: Id,
    /// Só para se saber qual é, antes de o abrir. O que conta é o que está no caso.
    pub case_number: String,
    pub case_key_version: u32,
    pub recovery_key: CaseKeyRecipient,
    pub wrapped_key: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) enum RecoveryVersion {
    #[serde(rename = "1.0")]
    V1,
}

impl Core {
    /// Os casos que estão na pasta de dados e que ninguém consegue abrir nesta instalação.
    pub(super) fn recoverable_cases(
        &self,
        work: &mut Work,
    ) -> Result<RecoverableCases, CommandError> {
        let db = self.db(&mut work.db)?;
        let users = db.users()?;
        let mut cases = Vec::new();
        let mut unreadable = 0;
        for (id, copy) in self.recovery_copies(db)? {
            if openable(db, &users, &id)? {
                continue;
            }
            match copy {
                Some(copy) => cases.push(RecoverableCase {
                    id,
                    number: copy.case_number,
                }),
                None => unreadable += 1,
            }
        }
        cases.sort_by(|one, other| one.number.cmp(&other.number));
        Ok(RecoverableCases {
            folder: self.folder.display().to_string(),
            cases,
            unreadable,
        })
    }

    /// Cada caso da pasta de dados e a sua cópia, ou `None` se não se perceber.
    ///
    /// Vale a da `app.db`, se a houver: o ficheiro pode ter sido mexido por quem chega à pasta.
    fn recovery_copies(
        &self,
        db: &AppDb,
    ) -> Result<Vec<(String, Option<RecoveryCopy>)>, CommandError> {
        let own = db.case_recovery_key()?;
        let mut copies = Vec::new();
        for (id, content) in recovery_files(&self.folder)? {
            let kept = match &own {
                Some(key) => db.recovery_copy(&id, &key.id)?.map(|copy| (key, copy)),
                None => None,
            };
            let copy = if let Some((key, copy)) = kept {
                Some(RecoveryCopy {
                    recovery_version: RecoveryVersion::V1,
                    case_id: parse_id(&id)?,
                    case_number: copy.case.number,
                    case_key_version: copy.key_version,
                    recovery_key: recipient(&key.id, RECOVERY_KEY_VERSION, &key.public_key)?,
                    wrapped_key: copy.wrapped_key,
                })
            } else {
                content
                    .and_then(|content| serde_json::from_str::<RecoveryCopy>(&content).ok())
                    .filter(|copy| String::from(copy.case_id) == id)
            };
            copies.push((id, copy));
        }
        Ok(copies)
    }

    /// Devolve o acesso a quem o pede e a um segundo membro, como num caso novo. Os membros que esta
    /// instalação não conhece deixam de constar: as suas contas ficaram na outra.
    pub(super) fn recover_case_access(
        &self,
        work: &mut Work,
        input: RecoverCaseInput,
    ) -> Result<(), CommandError> {
        let manager = self.verified_user()?;
        self.require_recent_authentication()?;
        let db = self.db(&mut work.db)?;
        let users = db.users()?;
        let copies = self.recovery_copies(db)?.into_iter();
        let copy = copies
            .filter(|(id, _)| *id == input.case_id)
            .find_map(|(_, copy)| copy);
        let copy = copy.ok_or(CommandErrorCode::CaseNotFound)?;
        // Enquanto alguém o abrir, é essa pessoa que restaura os outros, e não a chave de papel.
        if openable(db, &users, &input.case_id)? {
            return Err(CommandErrorCode::CaseChanged.into());
        }
        let pair = founders(&users, &manager, &input.second_member_id)?;
        let [manager, second] = &pair;
        // Sem abrir o caso, o que vem no ficheiro não está provado: o número só entra depois.
        let mut detail = json!({
            "caseId": input.case_id,
            "members": [manager.user.id, second.user.id],
        });
        let recovered = if may_be_password(input.code.expose()) {
            self.recovered_key(&copy, input.code, &pair)?
        } else {
            None
        };
        let Some(key) = recovered else {
            let action = action::CASE_RECOVERY_FAILED;
            let event = self.event(Some(&manager.user.id), action, None, detail)?;
            db.append(&[event])?;
            return Err(CommandErrorCode::RecoveryCodeWrong.into());
        };

        let mut file = CaseDb::open(&self.folder, &input.case_id, key.database_key.expose())
            .map_err(case_error)?;
        let info = file.info().map_err(case_error)?;
        let (known, unknown): (Vec<_>, Vec<_>) = file
            .members()
            .map_err(case_error)?
            .into_iter()
            .partition(|id| users.iter().any(|user| user.id == *id));
        let mut members = vec![manager.user.id.as_str(), second.user.id.as_str()];
        members.extend(known.iter().map(String::as_str));

        let number = db.listed_number(&input.case_id, &info.number)?;
        detail["caseNumber"] = json!(number);
        detail["recoveryKeyId"] = json!(copy.recovery_key.id);
        let event = self.event(Some(&manager.user.id), action::CASE_RECOVERED, None, detail)?;
        let custody = json!({
            "recoveryKeyId": copy.recovery_key.id,
            "members": pair.each_ref().map(|founder| with_key(founder.user, founder.key)),
            "unknownMembers": unknown,
        });
        // Primeiro o caso: ninguém passa a ter acesso sem isso constar da custódia. Se o resto
        // falhar, continua por recuperar, e repete-se.
        file.change(
            &CaseFileChange::Recover(&members),
            &custody_event(manager.user, &event, custody),
        )
        .map_err(change_error)?;

        let [first_key, second_key] = key.wrapped_keys;
        let user_copy = |founder: &super::cases::Founder<'_>, wrapped_key| NewCaseCopy {
            recipient: Recipient::User,
            recipient_id: founder.user.id.clone(),
            recipient_key_version: founder.key.version,
            wrapped_key,
        };
        let copies = [
            user_copy(manager, first_key),
            user_copy(second, second_key),
            NewCaseCopy {
                recipient: Recipient::Recovery,
                recipient_id: copy.recovery_key.id.into(),
                recipient_key_version: copy.recovery_key.key_version,
                wrapped_key: copy.wrapped_key,
            },
        ];
        let case = NewCase {
            id: &input.case_id,
            number: &number,
            key_version: copy.case_key_version,
            copies: &copies,
        };
        Ok(db.recover_case(&case, &info.status, &event)?)
    }

    /// `None` se o código não for o da chave para que a cópia foi cifrada.
    fn recovered_key(
        &self,
        copy: &RecoveryCopy,
        code: Secret,
        pair: &[super::cases::Founder<'_>; 2],
    ) -> Result<Option<keys::NewCaseKey<2>>, CommandError> {
        let [first, second] = pair;
        let to = |founder: &super::cases::Founder<'_>| {
            let key = founder.key;
            recipient(&founder.user.id, key.version, &key.public_key)
        };
        let recipients = [to(first)?, to(second)?];
        let request = protocol::RecoverCaseRequest {
            case_id: copy.case_id,
            case_key_version: copy.case_key_version,
            recovery_key: copy.recovery_key.clone(),
            code,
            wrapped_key: copy.wrapped_key.clone(),
            recipients: recipients.into(),
        };
        keys::recover_case(&*self.broker, &request)
    }
}

/// Se alguém consegue abrir o caso sem a chave de recuperação.
fn openable(db: &AppDb, users: &[UserRecord], case_id: &str) -> Result<bool, CommandError> {
    let copies = db.case_users(case_id)?;
    Ok(users
        .iter()
        .any(|user| access(user, &copies) == MemberAccess::Active))
}
