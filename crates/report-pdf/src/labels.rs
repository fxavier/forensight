//! O que os códigos do relatório querem dizer. As palavras são as do ecrã, e um teste compara-as com
//! `apps/desktop/src/messages.ts`. De um código que aqui não está, mostra-se o próprio código.

type Labels = &'static [(&'static str, &'static str)];

pub const STATES: Labels = &[
    ("DRAFT", "rascunho, não enviada"),
    (
        "NOT_DOWNLOADED",
        "chegou o aviso, mas a mensagem não foi descarregada para o telefone",
    ),
    ("CONTACT_DELETED", "apagado no telefone, que ainda o guarda"),
    (
        "NOTICE_ONLY",
        "encontrou-se só o aviso de uma mensagem. O telefone apaga-o quando a descarrega, e por isso ela pode ter sido recebida",
    ),
    (
        "PART_ONLY",
        "só uma parte de uma mensagem, sem se saber ao certo de qual, de quem nem quando. Pode ser o que uma mensagem que também se mostra dizia antes",
    ),
    ("WAITING", "à espera de ser enviada"),
    ("NOT_SENT", "o envio falhou"),
    ("NOT_MARKED_SENT", "o telefone não a marca como enviada"),
    ("MAYBE_NOT_SENT", "não se sabe se chegou a sair do telefone"),
    ("GROUP_EVENT", "alteração do grupo, e não uma mensagem"),
    (
        "OTHER_EVENT",
        "acontecimento da conversa, e não uma mensagem",
    ),
    ("MISSED", "não atendida"),
    ("NOT_ANSWERED", "não atendida"),
    ("VOICEMAIL", "correio de voz"),
    ("REJECTED", "rejeitada"),
    ("BLOCKED", "bloqueada"),
    ("ANSWERED_ELSEWHERE", "atendida noutro aparelho"),
    ("CALL_NOTICE", "aviso de uma chamada, e não uma mensagem"),
    (
        "REVOKED",
        "apagada para todos por quem a enviou, ou por um administrador do grupo",
    ),
    ("LOCATION", "localização"),
    ("CONTACT_CARD", "cartão de contacto"),
    ("POLL", "sondagem"),
    ("OTHER_KIND", "de um tipo que ainda não se conhece"),
    ("UNKNOWN_RESULT", "não se conhece o resultado"),
    ("ADMIN", "administrador"),
    ("NOT_ACTIVE", "já não está no grupo"),
    ("SELF", "a pessoa deste telefone"),
];

pub const MEDIA: Labels = &[
    ("IMAGE", "Imagem"),
    ("VIDEO", "Vídeo"),
    ("AUDIO", "Áudio"),
    ("DOCUMENT", "Documento"),
    ("GIF", "GIF"),
    ("STICKER", "Autocolante"),
    ("OTHER", "Ficheiro"),
];

pub const VERSIONS: Labels = &[
    (
        "BASE_REPLACED",
        "de uma parte da base que as alterações mais recentes substituíram",
    ),
    ("WAL_OLD", "de uma alteração anterior, no ficheiro «-wal»"),
    (
        "WAL_UNCOMMITTED",
        "de uma alteração que o telefone não chegou a confirmar, no ficheiro «-wal»",
    ),
    (
        "JOURNAL",
        "de como a base era antes de uma alteração, no ficheiro «-journal»",
    ),
];

pub const VERSION_FILES: Labels = &[
    ("BASE_REPLACED", "da própria base"),
    ("WAL_OLD", "do ficheiro «-wal»"),
    ("WAL_UNCOMMITTED", "do ficheiro «-wal»"),
    ("JOURNAL", "do ficheiro «-journal»"),
];

/// Num registo que está na base.
pub const ORIGINS: Labels = &[
    ("WAL_ONLY", "Na base, só nas alterações mais recentes"),
    ("WAL_MODIFIED", "Na base, alterada há pouco"),
];

/// Os avisos de uma análise que mudam o que se conclui de um registo. O número, se o há, fica à frente.
pub const NOTES: Labels = &[
    (
        "GROUP_CALL_PEOPLE",
        "chamadas de grupo só se sabe de uma pessoa, ou de nenhuma. Podem ter estado mais.",
    ),
    (
        "CALL_SETS",
        "chamadas com outras. As pessoas que se mostram em cada uma são as de todo o conjunto.",
    ),
    (
        "TWO_VERSIONS",
        "Esta base tem dados nas tabelas antigas e nas novas do WhatsApp. A mesma mensagem, ou a mesma pessoa, pode aparecer duas vezes.",
    ),
    (
        "NUMBERS_MISSING",
        "Não se conseguiram ler todos os contactos ou conversas, e algumas mensagens podem aparecer sem número, ou alguns contactos faltar ou aparecer sem nome ou sem número.",
    ),
    (
        "MEDIA_MISSING",
        "Não se conseguiu ler tudo o que a base diz dos ficheiros. Alguns podem aparecer como em falta, ou não aparecer, mesmo que estejam neste caso. Nas MMS, também pode faltar texto.",
    ),
];

/// Dos outros formatos mostra-se o código, que é o nome por que se conhecem.
pub const FORMATS: Labels = &[("UNKNOWN", "Não reconhecido"), ("EMPTY", "Vazio")];

pub const NAMES: Labels = &[
    ("MATCH", "condiz com o formato"),
    (
        "MISMATCH",
        "não condiz com o formato. Acontece também quando uma aplicação guarda o ficheiro com outro nome",
    ),
    ("NO_EXTENSION", "não tem"),
    ("UNKNOWN", "não se pôde comparar com o formato"),
];

pub const ENCRYPTION: Labels = &[
    (
        "ENCRYPTED",
        "cifrado, segundo a própria estrutura do ficheiro. Num arquivo, pode ser só uma parte do que lá está",
    ),
    (
        "POSSIBLE",
        "possível. Não se reconhece o formato, e os dados parecem ao acaso. Pode ser cifra, ou só compressão",
    ),
    ("NOT_SEEN", "sem sinais vistos. Não quer dizer que não haja"),
];

/// O que o parser diz que prova a cifra (`docs/06-INTEGRATION-CONTRACTS.md`, secção 9).
pub const PROOFS: Labels = &[
    ("ZIP_ENTRY", "num ficheiro de dentro do ZIP"),
    ("ZIP_DIRECTORY", "na lista de ficheiros do ZIP"),
    (
        "OFFICE_PACKAGE",
        "num documento do Office com o conteúdo cifrado",
    ),
    ("PDF_TRAILER", "no fim ou nas referências do PDF"),
    ("RAR_FILE", "num ficheiro de dentro do RAR"),
    ("RAR_HEADERS", "nos cabeçalhos do RAR"),
    ("SEVENZIP_FILE", "num ficheiro de dentro do 7z"),
    ("SEVENZIP_HEADERS", "nos cabeçalhos do 7z"),
    ("ODF_MANIFEST", "no manifesto do documento ODF"),
];

/// Estes não estão no ecrã com estas palavras.
pub const APPLICATIONS: Labels = &[
    ("ANDROID", "Telefone Android"),
    ("IPHONE", "iPhone"),
    ("WHATSAPP", "WhatsApp"),
];

pub const AREAS: Labels = &[
    (
        "RECORDS",
        "Mensagens SMS e MMS, chamadas, contactos e a descrição do telefone",
    ),
    (
        "WHATSAPP",
        "WhatsApp: imagens, vídeos, áudio e cópias cifradas",
    ),
    ("MEDIA", "Outras fotografias, vídeos e áudio"),
    ("OTHER", "Outros ficheiros"),
];

pub const CASE: Labels = &[
    ("OPEN", "Aberto"),
    ("CLOSED", "Fechado"),
    ("ARCHIVED", "Arquivado"),
];

pub const IMPORTS: Labels = &[
    ("COMPLETED", "Completa"),
    ("PARTIAL", "Parcial: nem tudo foi importado"),
    ("FAILED", "Falhou: nada foi importado"),
    ("CANCELLED", "Cancelada"),
    ("INTERRUPTED", "Interrompida antes de acabar"),
];

pub const VERIFICATIONS: Labels = &[
    ("COMPLETED", "completa"),
    ("CANCELLED", "cancelada a meio"),
    ("INTERRUPTED", "interrompida a meio"),
];

pub fn label(labels: Labels, code: &str) -> &str {
    let known = labels.iter().find(|(known, _)| *known == code);
    known.map_or(code, |(_, label)| label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_are_those_of_the_screen() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../apps/desktop/src/messages.ts"
        );
        let screen = std::fs::read_to_string(path).unwrap();
        for (code, label) in [STATES, MEDIA, VERSIONS, VERSION_FILES].concat() {
            let line = format!("[\"{code}\", \"{label}\"]");
            assert!(screen.contains(&line), "{line}");
        }
        for (code, label) in [APPLICATIONS, AREAS, CASE, ORIGINS].concat() {
            let line = format!("{code}: \"{label}\"");
            assert!(screen.contains(&line), "{line}");
        }
        for (code, label) in NOTES {
            let note = screen.split(&format!("case \"{code}\":")).nth(1).unwrap();
            assert!(note.split("case").next().unwrap().contains(label), "{code}");
        }
        for (_, label) in FORMATS {
            assert!(screen.contains(&format!("\"{label}\"")), "{label}");
        }
        // Um estado novo no ecrã tem de chegar aqui.
        let states = screen.split("const artifactStates = new Map([").nth(1);
        let states = states.unwrap().split("]);").next().unwrap();
        assert_eq!(states.matches("  [\"").count(), STATES.len());
    }

    /// Uma prova nova no parser também tem de ter palavras aqui.
    #[test]
    fn every_proof_has_words() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../app-services/src/session/files.rs"
        );
        let known = std::fs::read_to_string(path).unwrap();
        let known = known.split("const PROOFS").nth(1).unwrap();
        let known = known.split("];").next().unwrap();
        for (code, _) in PROOFS {
            assert!(known.contains(&format!("\"{code}\"")), "{code}");
        }
        assert_eq!(known.matches("    \"").count(), PROOFS.len());
    }
}
