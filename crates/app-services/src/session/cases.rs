//! Casos: criar, consultar, membros e estado.
//!
//! Quem é membro e o estado estão na `case.db`, com a custódia. A `app.db` tem as cópias da chave e
//! o estado para a lista. Não há transação que abranja as duas: a ordem das escritas é a que, se
//! for interrompida, não dá acesso a mais ninguém, e ao abrir o caso a `app.db` é acertada.

use domain_cases::{
    Candidate, CaseDetails, CaseStatus, MembersError, case_number, case_number_prefix,
    check_first_members, check_new_member, check_remaining,
};
use domain_identity::{Role, key_code};
use protocol::{CaseKeyRecipient, ErrorCode, Id};
use serde_json::{Value, json};
use storage_sqlite::{
    AppDb, AuditEvent, CaseChange, CaseCopy, CaseDb, CaseEntry, CaseFileChange, CaseInfo,
    CustodyEvent, NewCase, NewCaseCopy, NewCaseFile, Recipient, StorageError, StoredPublicKey,
    UserRecord,
};
use uuid::Uuid;

use super::{
    Core, Work, action,
    imports::parse_id,
    likeness,
    recovery::{RecoveryCopy, RecoveryVersion},
    report,
    verifications::{SHOWN, verification_view},
};
use crate::{
    broker::RequestError,
    command::{
        CaseCreated, CaseHeader, CaseMember, CaseSummary, CaseView, CommandError, CommandErrorCode,
        Coverage, CreateCaseInput, CustodyBreak, CustodyEntry, CustodyInput, CustodyView,
        MemberAccess, RestoreCaseMemberInput, SetCaseMemberInput,
    },
    keys,
};

/// Versão da chave de um caso novo. Só há outra depois de uma rotação.
const FIRST_KEY: u32 = 1;
/// A chave de recuperação ainda não tem versões: uma testada não se substitui.
pub(super) const RECOVERY_KEY_VERSION: u32 = 1;

/// Eventos de cada vez no ecrã.
const CUSTODY_PAGE: usize = 100;

/// Uma pessoa e a sua chave verificada, prontas a receber um caso.
pub(super) struct Founder<'a> {
    pub(super) user: &'a UserRecord,
    pub(super) key: &'a StoredPublicKey,
}

/// Um caso aberto por um dos seus membros.
pub(super) struct OpenCase {
    pub(super) file: CaseDb,
    pub(super) info: CaseInfo,
    members: Vec<String>,
    pub(super) copy: CaseCopy,
}

impl Core {
    /// Cria um caso com quem o pede e um segundo membro, que não precisa de estar presente.
    ///
    /// A ordem importa: a `case.db` fica completa antes de a `app.db` a conhecer. Uma falha pelo
    /// meio deixa, no máximo, uma pasta que só a chave de recuperação abre.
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

        let members = [&creator, &second].map(|founder| with_key(founder.user, founder.key));
        let member_ids = [creator.user.id.as_str(), second.user.id.as_str()];
        let event = self.event(
            Some(&creator.user.id),
            action::CASE_CREATED,
            None,
            json!({"caseId": id, "caseNumber": number, "members": member_ids}),
        )?;
        let custody = custody_event(
            creator.user,
            &event,
            json!({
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
        );
        let [first_key, second_key, recovery_key] = created.wrapped_keys;
        let recovery_copy = serde_json::to_string(&RecoveryCopy {
            recovery_version: RecoveryVersion::V1,
            case_id: parse_id(&id)?,
            case_number: number.clone(),
            case_key_version: FIRST_KEY,
            recovery_key: recipient(&recovery.id, RECOVERY_KEY_VERSION, &recovery.public_key)?,
            wrapped_key: recovery_key.clone(),
        });
        CaseDb::create(
            &self.folder,
            created.database_key.expose(),
            &NewCaseFile {
                id: &id,
                number: &number,
                details: &details,
                members: &member_ids,
                recovery: &recovery_copy.map_err(|_| CommandErrorCode::InternalError)?,
            },
            &custody,
        )?;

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
            let entry = copy.case.clone();
            let header = match self.open_copy(db, copy) {
                Ok(case) => Some((
                    CaseHeader {
                        reference: case.info.details.reference,
                        title: case.info.details.title,
                    },
                    case.info.status,
                )),
                // Foi retirado, e a cópia que sobrava já não conta.
                Err(error) if error.code == CommandErrorCode::CaseNotFound => continue,
                Err(error) if error.code == CommandErrorCode::BrokerUnavailable => {
                    return Err(error);
                }
                Err(_) => None,
            };
            cases.push(match header {
                // O estado que conta é o do caso.
                Some((header, status)) => summary(CaseEntry { status, ..entry }, Some(header))?,
                None => summary(entry, None)?,
            });
        }
        Ok(cases)
    }

    pub(super) fn case(&self, work: &mut Work, case_id: &str) -> Result<CaseView, CommandError> {
        let running = work.running.as_ref();
        let verifying = running.is_some_and(|running| running.verifies(case_id));
        let exporting = running.is_some_and(|running| running.exports(case_id));
        let unrecorded = Id::try_from(case_id.to_owned()).ok();
        let unrecorded = unrecorded.and_then(|id| work.unrecorded.get(&id).copied());
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, case_id)?;
        let OpenCase {
            info,
            members,
            mut file,
            copy,
        } = case;
        let users = db.users()?;
        let copies = db.case_users(case_id)?;
        let user_id = self.session()?.user_id;
        let opened_by = users.iter().find(|user| user.id == user_id);
        let opened_by = opened_by.ok_or(CommandErrorCode::AccountChanged)?;
        // Antes de apurar, que fica com o ficheiro. Uma verificação não muda com isso.
        let verifications = file.verifications(SHOWN).map_err(case_error)?;
        let incidents = file.objects_with_incidents().map_err(case_error)?;
        // Falhar aqui não impede de ver o caso, mas diz-se.
        if work.running.is_none()
            && info.status == "OPEN"
            && let Err(error) = likeness::recover(&mut file)
        {
            report("likeness not recovered", &error);
        }
        let unresolved = self
            .recover_imports(work, case_id, file, &copy, opened_by)
            .inspect_err(|error| report("vault not reconciled", error))
            .ok()
            .flatten();
        let members = members.iter().map(|id| {
            // As contas nunca são apagadas: um membro desconhecido não se esconde.
            let user = users.iter().find(|user| user.id == *id);
            user.map(|user| CaseMember {
                id: user.id.clone(),
                name: person(user),
                role: user.role,
                access: access(user, &copies),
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
            unresolved,
            incidents,
            verifying,
            exporting,
            unrecorded,
            verifications: verifications
                .into_iter()
                .map(verification_view)
                .collect::<Result<_, _>>()?,
        })
    }

    pub(super) fn custody(
        &self,
        work: &mut Work,
        input: &CustodyInput,
    ) -> Result<CustodyView, CommandError> {
        let db = self.db(&mut work.db)?;
        let file = self.open_case(db, &input.case_id)?.file;
        let (events, intact) = file.custody().map_err(case_error)?;
        let anchoring = self.anchoring(&input.case_id, &file, &events)?;
        // ponytail: lê e verifica a cadeia inteira por página. Só pesa com centenas de milhares de
        // eventos; nessa altura, verificar uma vez e ler as páginas da base.
        let end = input.before.map_or(events.len(), |before| {
            events.partition_point(|event| event.seq < before)
        });
        let start = end.saturating_sub(CUSTODY_PAGE);
        let page = events.get(start..end).unwrap_or_default();
        let entries = page.iter().map(|event| {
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
                detail: subject(&event.payload["detail"]),
                object_id: event.payload["detail"]["objectId"]
                    .as_str()
                    .map(str::to_owned),
                coverage: coverage(&event.payload["detail"]),
                file_left: event.payload["detail"]["fileLeft"] == true,
            }
        });
        Ok(CustodyView {
            events: entries.collect(),
            total: u32::try_from(events.len()).unwrap_or(u32::MAX),
            earlier: start > 0,
            broken: intact.err().map(|found| CustodyBreak {
                seq: found.seq,
                kind: found.kind.into(),
            }),
            anchoring,
        })
    }

    /// Cópias que a chave aberta na sessão consegue usar.
    fn own_copies(&self, db: &AppDb) -> Result<Vec<CaseCopy>, CommandError> {
        let session = self.session()?;
        let (version, _) = session.key().ok_or(CommandErrorCode::PasswordRequired)?;
        Ok(db.case_copies(&session.user_id, version)?)
    }

    /// Abre um caso do dono da sessão. Um caso alheio e um que não existe dão a mesma resposta.
    pub(super) fn open_case(
        &self,
        db: &mut AppDb,
        case_id: &str,
    ) -> Result<OpenCase, CommandError> {
        let copies = self.own_copies(db)?;
        let copy = copies.into_iter().find(|copy| copy.case.id == case_id);
        self.open_copy(db, copy.ok_or(CommandErrorCode::CaseNotFound)?)
    }

    fn open_copy(&self, db: &mut AppDb, copy: CaseCopy) -> Result<OpenCase, CommandError> {
        let id = &copy.case.id;
        let key = keys::open_case(&*self.broker, id, copy.key_version, &copy.wrapped_key);
        let key = key.map_err(|error| match error {
            RequestError::Refused(ErrorCode::IntegrityCheckFailed) => {
                CommandErrorCode::CaseUnreadable.into()
            }
            error => CommandError::from(error),
        })?;
        let file = CaseDb::open(&self.folder, id, key.expose()).map_err(case_error)?;
        let case = OpenCase {
            info: file.info().map_err(case_error)?,
            members: file.members().map_err(case_error)?,
            file,
            copy,
        };
        // Falhar aqui não dá acesso a ninguém: quem decide é a lista de membros, a seguir.
        if let Err(error) = self.reconcile(db, &case) {
            report("case not reconciled", &error);
        }
        if !case.members.contains(&self.session()?.user_id) {
            return Err(CommandErrorCode::CaseNotFound.into());
        }
        Ok(case)
    }

    /// Acerta a `app.db` pelo que está no caso, se uma mudança tiver sido interrompida.
    fn reconcile(&self, db: &mut AppDb, case: &OpenCase) -> Result<(), CommandError> {
        let entry = &case.copy.case;
        let detail = json!({"caseId": entry.id, "caseNumber": entry.number});
        if entry.status != case.info.status {
            let event = self.event(None, action::CASE_RECONCILED, None, detail.clone())?;
            db.change_case(&entry.id, &CaseChange::Status(&case.info.status), &event)?;
        }
        for (user, _) in db.case_users(&entry.id)? {
            if !case.members.contains(&user) {
                let target = Some(user.as_str());
                let event = self.event(None, action::CASE_RECONCILED, target, detail.clone())?;
                db.change_case(&entry.id, &CaseChange::Revoke(&user), &event)?;
            }
        }
        Ok(())
    }

    /// Inclui ou retira um membro. Retirar não apaga o que a pessoa já possa ter copiado.
    pub(super) fn set_case_member(
        &self,
        work: &mut Work,
        input: &SetCaseMemberInput,
    ) -> Result<(), CommandError> {
        let manager = self.session()?.user_id;
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, &input.case_id)?;
        let users = db.users()?;
        let find = |id: &str| users.iter().find(|user| user.id == id);
        let manager = find(&manager).ok_or(CommandErrorCode::AccountChanged)?;
        let person = find(&input.user_id).ok_or(CommandErrorCode::MemberNotEligible)?;
        if case.members.contains(&person.id) == input.member {
            return Err(CommandErrorCode::CaseChanged.into());
        }
        if input.member {
            return self.add_member(db, case, manager, person);
        }
        // Um responsável com a conta reposta não conta: depende de outro membro para voltar.
        let copies = db.case_users(&input.case_id)?;
        let remaining: Vec<_> = case
            .members
            .iter()
            .filter(|id| **id != person.id)
            .filter_map(|id| find(id))
            .map(|user| (user.role, access(user, &copies) == MemberAccess::Active))
            .collect();
        check_remaining(&remaining).map_err(members_error)?;

        let event = self.case_event(manager, action::CASE_MEMBER_REMOVED, &case, Some(person))?;
        let custody = custody_event(manager, &event, member(person));
        let mut file = case.file;
        // Primeiro o caso: a partir daqui a cópia já não serve, mesmo que não chegue a ser revogada.
        file.change(&CaseFileChange::RemoveMember(&person.id), &custody)
            .map_err(change_error)?;
        self.shown_to(&input.case_id, &person.id, false);
        follow(db, &input.case_id, &CaseChange::Revoke(&person.id), &event);
        Ok(())
    }

    fn add_member(
        &self,
        db: &mut AppDb,
        case: OpenCase,
        manager: &UserRecord,
        person: &UserRecord,
    ) -> Result<(), CommandError> {
        if !person.enabled {
            return Err(CommandErrorCode::MemberNotEligible.into());
        }
        check_new_member(Candidate {
            user_id: &person.id,
            role: person.role,
            key_verified: verified_key(person).is_some(),
        })
        .map_err(members_error)?;
        let key = verified_key(person).ok_or(CommandErrorCode::MemberNotVerified)?;
        let id = &case.copy.case.id;
        let version = case.copy.key_version;
        let copy = self.copy_for(&case, person, key)?;
        let mut event = self.case_event(manager, action::CASE_MEMBER_ADDED, &case, Some(person))?;
        event.payload["keyVersion"] = json!(key.version);
        let custody = custody_event(manager, &event, with_key(person, key));
        // Primeiro a cópia: enquanto a pessoa não constar do caso, não lhe serve de nada.
        db.change_case(id, &CaseChange::Grant(&copy, version), &event)?;
        let mut file = case.file;
        let added = file.change(&CaseFileChange::AddMember(&person.id), &custody);
        if added.is_err() {
            // Se isto também falhar, é revogada da próxima vez que alguém abrir o caso.
            let undone = self
                .event(
                    None,
                    action::CASE_RECONCILED,
                    Some(&person.id),
                    event.payload,
                )
                .and_then(|event| {
                    Ok(db.change_case(id, &CaseChange::Revoke(&person.id), &event)?)
                });
            if let Err(error) = undone {
                report("case copy not revoked", &error);
            }
        } else {
            self.shown_to(id, &person.id, true);
        }
        added.map_err(change_error)
    }

    /// O trabalho que corre só diz de que caso é aos membros dele.
    fn shown_to(&self, case_id: &str, user_id: &str, member: bool) {
        if let Some(shown) = &mut super::lock(&self.view).activity {
            shown.member(case_id, user_id, member);
        }
    }

    /// Volta a dar acesso a quem consta como membro e teve a conta reposta (ADR-021). Qualquer
    /// membro o pode fazer; incluir alguém novo é só para o responsável.
    pub(super) fn restore_case_member(
        &self,
        work: &mut Work,
        input: &RestoreCaseMemberInput,
    ) -> Result<(), CommandError> {
        let actor = self.session()?.user_id;
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, &input.case_id)?;
        let users = db.users()?;
        let find = |id: &str| users.iter().find(|user| user.id == id);
        let actor = find(&actor).ok_or(CommandErrorCode::AccountChanged)?;
        // Quem foi retirado não se restaura.
        let person = find(&input.user_id).filter(|user| case.members.contains(&user.id));
        let person = person.ok_or(CommandErrorCode::CaseChanged)?;
        // Um membro não passa a administrador, mas aqui não se confia nisso (KEY-003).
        if !person.enabled || person.role == Role::Admin {
            return Err(CommandErrorCode::MemberNotEligible.into());
        }
        if access(person, &db.case_users(&input.case_id)?) == MemberAccess::Active {
            return Err(CommandErrorCode::CaseChanged.into());
        }
        let key = verified_key(person).ok_or(CommandErrorCode::MemberNotVerified)?;
        let copy = self.copy_for(&case, person, key)?;
        let mut event =
            self.case_event(actor, action::CASE_MEMBER_RESTORED, &case, Some(person))?;
        event.payload["keyVersion"] = json!(key.version);
        let custody = custody_event(actor, &event, with_key(person, key));
        let version = case.copy.key_version;
        let mut file = case.file;
        // Primeiro o caso: ninguém volta a ter acesso sem isso constar da custódia. Se o resto
        // falhar, repete-se.
        file.change(&CaseFileChange::RestoreMember(&person.id), &custody)
            .map_err(change_error)?;
        db.change_case(&input.case_id, &CaseChange::Grant(&copy, version), &event)?;
        Ok(())
    }

    /// Cópia da chave de um caso para mais uma pessoa.
    fn copy_for(
        &self,
        case: &OpenCase,
        person: &UserRecord,
        key: &StoredPublicKey,
    ) -> Result<NewCaseCopy, CommandError> {
        Ok(NewCaseCopy {
            recipient: Recipient::User,
            recipient_id: person.id.clone(),
            recipient_key_version: key.version,
            wrapped_key: keys::grant_case(
                &*self.broker,
                &case.copy.case.id,
                case.copy.key_version,
                &case.copy.wrapped_key,
                recipient(&person.id, key.version, &key.public_key)?,
            )?,
        })
    }

    pub(super) fn set_case_status(
        &self,
        work: &mut Work,
        case_id: &str,
        next: CaseStatus,
        reason: Option<&str>,
    ) -> Result<(), CommandError> {
        let manager = self.session()?.user_id;
        let importing = work
            .running
            .as_ref()
            .is_some_and(|running| running.writes_in(case_id));
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, case_id)?;
        // Recusar depois o objeto deixá-lo-ia por registar: espera-se pelo fim.
        if importing {
            return Err(CommandErrorCode::ImportRunning.into());
        }
        if !status(&case.info.status)?.can_become(next) {
            return Err(CommandErrorCode::CaseChanged.into());
        }
        let users = db.users()?;
        let manager = users.iter().find(|user| user.id == manager);
        let manager = manager.ok_or(CommandErrorCode::AccountChanged)?;
        let action = match next {
            CaseStatus::Open => action::CASE_REOPENED,
            CaseStatus::Closed => action::CASE_CLOSED,
            CaseStatus::Archived => action::CASE_ARCHIVED,
        };
        let event = self.case_event(manager, action, &case, None)?;
        // O motivo pode falar do caso: fica só na custódia.
        let detail = reason.map_or_else(|| json!({}), |reason| json!({"reason": reason}));
        let change = CaseFileChange::Status {
            from: &case.info.status,
            to: next.as_str(),
        };
        let mut file = case.file;
        file.change(&change, &custody_event(manager, &event, detail))
            .map_err(change_error)?;
        follow(db, case_id, &CaseChange::Status(next.as_str()), &event);
        if next != CaseStatus::Open {
            self.sign_after(&mut file, case_id);
        }
        Ok(())
    }

    /// Evento da auditoria sobre um caso, só com o que se pode saber fora dele.
    fn case_event(
        &self,
        actor: &UserRecord,
        action: &'static str,
        case: &OpenCase,
        target: Option<&UserRecord>,
    ) -> Result<AuditEvent, CommandError> {
        let entry = &case.copy.case;
        let detail = json!({"caseId": entry.id, "caseNumber": entry.number});
        let target = target.map(|user| user.id.as_str());
        self.event(Some(&actor.id), action, target, detail)
    }
}

/// Leva à `app.db` uma mudança que já está no caso e na custódia. Se falhar, a mudança está feita na
/// mesma: dizer o contrário levava a pessoa a repeti-la. É acertada da próxima vez que se abrir o caso.
fn follow(db: &mut AppDb, case_id: &str, change: &CaseChange<'_>, event: &AuditEvent) {
    if let Err(error) = db.change_case(case_id, change, event) {
        report("case change not followed", &error.into());
    }
}

/// Um caso danificado não é a instalação danificada.
pub(super) fn case_error(error: StorageError) -> CommandError {
    match error {
        StorageError::Unreadable => CommandErrorCode::CaseUnreadable.into(),
        error => error.into(),
    }
}

/// As duas primeiras pessoas de um caso, se o puderem começar (CASE-002, KEY-006).
pub(super) fn founders<'a>(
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
    check_first_members(first, other).map_err(members_error)?;
    let founder = |user: &'a UserRecord| -> Result<Founder<'a>, CommandError> {
        let key = verified_key(user).ok_or(CommandErrorCode::MemberNotVerified)?;
        Ok(Founder { user, key })
    };
    Ok([founder(pair[0])?, founder(pair[1])?])
}

fn members_error(error: MembersError) -> CommandErrorCode {
    match error {
        MembersError::NotEligible => CommandErrorCode::MemberNotEligible,
        MembersError::KeyNotVerified => CommandErrorCode::MemberNotVerified,
        MembersError::NoManager => CommandErrorCode::ManagerRequired,
        MembersError::TooFew => CommandErrorCode::TwoMembersRequired,
    }
}

pub(super) fn change_error(error: StorageError) -> CommandError {
    match error {
        StorageError::Conflict => CommandErrorCode::CaseChanged.into(),
        error => case_error(error),
    }
}

/// Se um membro consegue abrir o caso com a chave que usa agora.
pub(super) fn access(user: &UserRecord, copies: &[(String, u32)]) -> MemberAccess {
    let has_copy = |key: &StoredPublicKey| {
        copies
            .iter()
            .any(|(id, version)| *id == user.id && *version == key.version)
    };
    match &user.key {
        _ if !user.enabled => MemberAccess::None,
        Some(key) if has_copy(key) => MemberAccess::Active,
        Some(key) if key.verification.is_some() => MemberAccess::Restorable,
        _ => MemberAccess::None,
    }
}

/// Uma pessoa, como fica na custódia.
fn member(user: &UserRecord) -> Value {
    json!({
        "userId": user.id,
        "username": user.username,
        "displayName": user.display_name,
        "role": user.role.as_str(),
    })
}

/// Uma pessoa e a chave para que se cifrou a do caso.
pub(super) fn with_key(user: &UserRecord, key: &StoredPublicKey) -> Value {
    let mut member = member(user);
    member["keyVersion"] = json!(key.version);
    member["keyCode"] = json!(key_code(&user.id, key.version, &key.public_key));
    member
}

/// O evento de custódia que acompanha um da auditoria: a mesma ação, à mesma hora.
pub(super) fn custody_event(actor: &UserRecord, event: &AuditEvent, detail: Value) -> CustodyEvent {
    CustodyEvent {
        id: Uuid::now_v7().to_string(),
        actor_id: actor.id.clone(),
        actor_name: person(actor),
        action: event.action,
        detail,
        occurred_at: event.occurred_at.clone(),
    }
}

/// O que se mostra do conteúdo de um evento: o motivo, a pessoa a que diz respeito, a origem de uma
/// importação, o hash de um objeto ou onde se guardou um checkpoint.
fn subject(detail: &Value) -> Option<String> {
    let text = |name: &str| detail.get(name).and_then(Value::as_str);
    let person = || Some(format!("{} ({})", text("displayName")?, text("username")?));
    // Uma importação anulada: qual, e porquê.
    if let (Some(source), Some(reason)) = (text("sourceDescription"), text("reason")) {
        return Some(format!("{source}: {reason}"));
    }
    // De que telefone veio.
    if let (Some(source), Some(device)) =
        (text("sourceDescription"), detail.pointer("/device/device"))
    {
        let of = |name: &str| device.get(name).and_then(Value::as_str).unwrap_or_default();
        let (maker, model, serial) = (of("manufacturer"), of("model"), of("serial"));
        return Some(format!("{source} ({maker} {model}, {serial})"));
    }
    // Que lista de hashes, com o do ficheiro dela.
    if let (Some(list), Some(hash)) = (text("listName"), text("sha256")) {
        let version = text("listVersion").map(|version| format!(" ({version})"));
        return Some(format!(
            "{list}{}, SHA-256 {hash}",
            version.unwrap_or_default()
        ));
    }
    if let Some(file) = text("fileName") {
        // O de um pacote é o do manifesto, que cobre tudo o que ele tem.
        let hash = text("sha256").or_else(|| text("manifestSha256"));
        return Some(match (text("reasonCode"), hash) {
            (Some(reason), _) => reason.to_owned(),
            (None, Some(hash)) => {
                let pdf = |name: &str| detail.pointer(name).and_then(Value::as_str);
                match (pdf("/pdf/fileName"), pdf("/pdf/sha256")) {
                    (Some(pdf), Some(own)) => {
                        format!("{file}, SHA-256 {hash}; {pdf}, SHA-256 {own}")
                    }
                    _ => format!("{file}, SHA-256 {hash}"),
                }
            }
            (None, None) => file.to_owned(),
        });
    }
    [
        "reason",
        "sourceDescription",
        "sha256",
        "reasonCode",
        "location",
    ]
    .into_iter()
    .find_map(text)
    .map(str::to_owned)
    .or_else(person)
}

/// Quanto uma verificação chegou a ver. Só os eventos de uma verificação que acabou o têm.
fn coverage(detail: &Value) -> Option<Coverage> {
    let count = |name: &str| u32::try_from(detail.get(name)?.as_u64()?).ok();
    Some(Coverage {
        checked: count("checked")?,
        total: count("total")?,
        quarantined: count("quarantined")?,
    })
}

fn verified_key(user: &UserRecord) -> Option<&StoredPublicKey> {
    user.key.as_ref().filter(|key| key.verification.is_some())
}

pub(super) fn person(user: &UserRecord) -> String {
    format!("{} ({})", user.display_name, user.username)
}

pub(super) fn recipient(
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
