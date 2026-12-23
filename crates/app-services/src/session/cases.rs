//! Casos: criar, listar e consultar. A pertença a um caso é ter uma cópia da sua chave.

use domain_cases::{
    Candidate, CaseDetails, CaseStatus, MembersError, case_number, case_number_prefix,
    check_first_members,
};
use domain_identity::{Role, key_code};
use protocol::{CaseKeyRecipient, ErrorCode, Id};
use serde_json::{Value, json};
use storage_sqlite::{
    AppDb, CaseCopy, CaseDb, CaseEntry, CustodyEvent, NewCase, NewCaseCopy, NewCaseFile, Recipient,
    StorageError, StoredPublicKey, UserRecord,
};
use uuid::Uuid;

use super::{Core, Work, action};
use crate::{
    broker::RequestError,
    command::{
        CaseCreated, CaseHeader, CaseMember, CaseSummary, CaseView, CommandError, CommandErrorCode,
        CreateCaseInput, CustodyBreak, CustodyEntry, CustodyView,
    },
    keys,
};

/// Versão da chave de um caso novo. Só há outra depois de uma rotação.
const FIRST_KEY: u32 = 1;
/// A chave de recuperação ainda não tem versões: uma testada não se substitui.
const RECOVERY_KEY_VERSION: u32 = 1;

/// Uma pessoa e a sua chave verificada, prontas a receber um caso.
struct Founder<'a> {
    user: &'a UserRecord,
    key: &'a StoredPublicKey,
}

impl Core {
    /// Cria um caso com quem o pede e um segundo membro, que não precisa de estar presente.
    ///
    /// A ordem importa: a `case.db` fica completa antes de a `app.db` a conhecer. Uma falha pelo
    /// meio deixa, no máximo, uma pasta cuja chave ninguém tem, e nunca um caso por abrir.
    pub(super) fn create_case(
        &self,
        work: &mut Work,
        input: &CreateCaseInput,
    ) -> Result<CaseCreated, CommandError> {
        let creator = self.verified_user()?;
        let db = self.db(&mut work.db)?;
        let details = CaseDetails::parse(
            &input.reference,
            &input.title,
            &input.classification,
            &input.process_number,
        )
        .ok_or(CommandErrorCode::InvalidCaseDetails)?;
        // KEY-004: sem ela, perder as palavras-passe era perder o caso.
        let recovery = db
            .case_recovery_key()?
            .ok_or(CommandErrorCode::RecoveryKeyMissing)?;
        let users = db.users()?;
        let [creator, second] = founders(&users, &creator, &input.second_member_id)?;

        let id = Uuid::now_v7().to_string();
        let now = self.clock.now();
        let year = now.wall.year();
        let number = case_number(year, db.next_case(&case_number_prefix(year))?);

        let member = |founder: &Founder<'_>| {
            let key = founder.key;
            recipient(&founder.user.id, key.version, &key.public_key)
        };
        let recipients = [
            member(&creator)?,
            member(&second)?,
            recipient(&recovery.id, RECOVERY_KEY_VERSION, &recovery.public_key)?,
        ];
        let created = keys::create_case(&*self.broker, &id, recipients)?;

        let members = [&creator, &second].map(|founder| {
            json!({
                "userId": founder.user.id,
                "username": founder.user.username,
                "displayName": founder.user.display_name,
                "role": founder.user.role.as_str(),
                "keyVersion": founder.key.version,
                "keyCode": key_code(&founder.user.id, founder.key.version, &founder.key.public_key),
            })
        });
        let member_ids = [creator.user.id.as_str(), second.user.id.as_str()];
        let event = self.event(
            Some(&creator.user.id),
            action::CASE_CREATED,
            None,
            json!({"caseId": id, "caseNumber": number, "members": member_ids}),
        )?;
        let custody = CustodyEvent {
            id: Uuid::now_v7().to_string(),
            actor_id: creator.user.id.clone(),
            actor_name: person(creator.user),
            action: action::CASE_CREATED,
            detail: json!({
                "caseNumber": number,
                "reference": details.reference,
                "title": details.title,
                "classification": details.classification,
                "processNumber": details.process_number,
                "members": members,
                "recoveryKey": {
                    "id": recovery.id,
                    "createdBy": recovery.created_by,
                    "createdAt": recovery.created_at,
                },
            }),
            occurred_at: event.occurred_at.clone(),
        };
        CaseDb::create(
            &self.folder,
            created.database_key.expose(),
            &NewCaseFile {
                id: &id,
                number: &number,
                details: &details,
                members: &member_ids,
            },
            &custody,
        )?;

        let [first_key, second_key, recovery_key] = created.wrapped_keys;
        let copy = |recipient, id: &str, version, wrapped_key| NewCaseCopy {
            recipient,
            recipient_id: id.to_owned(),
            recipient_key_version: version,
            wrapped_key,
        };
        let copies = [
            copy(
                Recipient::User,
                member_ids[0],
                creator.key.version,
                first_key,
            ),
            copy(
                Recipient::User,
                member_ids[1],
                second.key.version,
                second_key,
            ),
            copy(
                Recipient::Recovery,
                &recovery.id,
                RECOVERY_KEY_VERSION,
                recovery_key,
            ),
        ];
        // Se isto falhar, a pasta fica: apagá-la seria pior se a escrita afinal tiver chegado ao disco.
        db.create_case(
            &NewCase {
                id: &id,
                number: &number,
                key_version: FIRST_KEY,
                copies: &copies,
            },
            &event,
        )?;
        Ok(CaseCreated { id, number })
    }

    /// Os casos do próprio, com referência e título; ao administrador, todos, só com número e
    /// estado (CASE-003).
    // ponytail: abre a base de cada caso; se alguém tiver centenas, passar a ler por páginas.
    pub(super) fn cases(&self, work: &mut Work) -> Result<Vec<CaseSummary>, CommandError> {
        let db = self.db(&mut work.db)?;
        if self.session()?.role == Role::Admin {
            let cases = db.cases()?.into_iter();
            return cases.map(|case| summary(case, None)).collect();
        }
        let mut cases = Vec::new();
        for copy in self.own_copies(db)? {
            // Um caso danificado não esconde os outros. Sem broker, nenhum se pode ler.
            let header = match self
                .open_copy(&copy)
                .and_then(|case| case.info().map_err(case_error))
            {
                Ok(info) => Some(CaseHeader {
                    reference: info.details.reference,
                    title: info.details.title,
                }),
                Err(error) if error.code == CommandErrorCode::BrokerUnavailable => {
                    return Err(error);
                }
                Err(_) => None,
            };
            cases.push(summary(copy.case, header)?);
        }
        Ok(cases)
    }

    pub(super) fn case(&self, work: &mut Work, case_id: &str) -> Result<CaseView, CommandError> {
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, case_id)?;
        let info = case.info().map_err(case_error)?;
        let users = db.users()?;
        let members = case.members().map_err(case_error)?;
        let members = members.iter().map(|id| {
            // As contas nunca são apagadas: um membro desconhecido não se esconde.
            let user = users.iter().find(|user| user.id == *id);
            user.map(|user| CaseMember {
                name: person(user),
                role: user.role,
            })
            .ok_or(CommandErrorCode::CaseUnreadable)
        });
        Ok(CaseView {
            id: case_id.to_owned(),
            number: info.number,
            status: status(&info.status)?,
            reference: info.details.reference,
            title: info.details.title,
            classification: info.details.classification,
            process_number: info.details.process_number,
            created_at: info.created_at,
            members: members.collect::<Result<_, _>>()?,
        })
    }

    pub(super) fn custody(
        &self,
        work: &mut Work,
        case_id: &str,
    ) -> Result<CustodyView, CommandError> {
        let db = self.db(&mut work.db)?;
        let (events, intact) = self.open_case(db, case_id)?.custody().map_err(case_error)?;
        let events = events.into_iter().map(|event| {
            // Num evento alterado pode faltar qualquer campo.
            let text = |name: &str| {
                let value = event.payload.get(name).and_then(Value::as_str);
                value.map(str::to_owned)
            };
            CustodyEntry {
                seq: event.seq,
                action: text("action"),
                actor: text("actorName"),
                occurred_at: text("occurredAt"),
            }
        });
        Ok(CustodyView {
            events: events.collect(),
            broken: intact.err().map(|found| CustodyBreak {
                seq: found.seq,
                kind: found.kind.into(),
            }),
        })
    }

    /// Cópias que a chave aberta na sessão consegue usar.
    fn own_copies(&self, db: &AppDb) -> Result<Vec<CaseCopy>, CommandError> {
        let session = self.session()?;
        let (version, _) = session.key().ok_or(CommandErrorCode::PasswordRequired)?;
        Ok(db.case_copies(&session.user_id, version)?)
    }

    /// Abre um caso do dono da sessão. Um caso alheio e um que não existe dão a mesma resposta.
    fn open_case(&self, db: &AppDb, case_id: &str) -> Result<CaseDb, CommandError> {
        let copies = self.own_copies(db)?;
        let copy = copies.iter().find(|copy| copy.case.id == case_id);
        self.open_copy(copy.ok_or(CommandErrorCode::CaseNotFound)?)
    }

    fn open_copy(&self, copy: &CaseCopy) -> Result<CaseDb, CommandError> {
        let id = &copy.case.id;
        let key = keys::open_case(&*self.broker, id, copy.key_version, &copy.wrapped_key);
        let key = key.map_err(|error| match error {
            RequestError::Refused(ErrorCode::IntegrityCheckFailed) => {
                CommandErrorCode::CaseUnreadable.into()
            }
            error => CommandError::from(error),
        })?;
        CaseDb::open(&self.folder, id, key.expose()).map_err(case_error)
    }
}

/// Um caso danificado não é a instalação danificada.
fn case_error(error: StorageError) -> CommandError {
    match error {
        StorageError::Unreadable => CommandErrorCode::CaseUnreadable.into(),
        error => error.into(),
    }
}

/// As duas primeiras pessoas de um caso, se o puderem começar (CASE-002, KEY-006).
fn founders<'a>(
    users: &'a [UserRecord],
    creator: &str,
    second: &str,
) -> Result<[Founder<'a>; 2], CommandError> {
    let find = |id: &str| {
        let user = users.iter().find(|user| user.id == id && user.enabled);
        user.ok_or(CommandErrorCode::MemberNotEligible)
    };
    let pair = [find(creator)?, find(second)?];
    let [first, other] = pair.map(|user| Candidate {
        user_id: &user.id,
        role: user.role,
        key_verified: verified_key(user).is_some(),
    });
    check_first_members(first, other).map_err(|error| match error {
        MembersError::NotEligible => CommandErrorCode::MemberNotEligible,
        MembersError::KeyNotVerified => CommandErrorCode::MemberNotVerified,
        MembersError::NoManager => CommandErrorCode::ManagerRequired,
    })?;
    let founder = |user: &'a UserRecord| -> Result<Founder<'a>, CommandError> {
        let key = verified_key(user).ok_or(CommandErrorCode::MemberNotVerified)?;
        Ok(Founder { user, key })
    };
    Ok([founder(pair[0])?, founder(pair[1])?])
}

fn verified_key(user: &UserRecord) -> Option<&StoredPublicKey> {
    user.key.as_ref().filter(|key| key.verification.is_some())
}

fn person(user: &UserRecord) -> String {
    format!("{} ({})", user.display_name, user.username)
}

fn recipient(
    id: &str,
    key_version: u32,
    public_key: &str,
) -> Result<CaseKeyRecipient, CommandError> {
    Ok(CaseKeyRecipient {
        id: Id::try_from(id.to_owned()).map_err(|_| CommandErrorCode::InternalError)?,
        key_version,
        public_key: public_key.to_owned(),
    })
}

fn status(text: &str) -> Result<CaseStatus, CommandError> {
    // O CHECK das tabelas só deixa entrar estados conhecidos.
    Ok(CaseStatus::parse(text).ok_or(CommandErrorCode::InternalError)?)
}

fn summary(case: CaseEntry, header: Option<CaseHeader>) -> Result<CaseSummary, CommandError> {
    Ok(CaseSummary {
        status: status(&case.status)?,
        id: case.id,
        number: case.number,
        header,
    })
}
