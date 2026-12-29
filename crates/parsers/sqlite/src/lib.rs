//! Leitor forense de SQLite com WAL. Só lê: nunca aplica um checkpoint nem repara.
//!
//! As linhas vivas são iguais às do SQLite oficial. As recuperadas são indícios: saem sempre com a
//! origem `Recovered`, e nunca se podem apresentar como vivas. O que não se leu gera um aviso.
//!
//! Não se procuram apagados nas tabelas `WITHOUT ROWID`, nos índices em uso nem na lista de tabelas
//! (`sqlite_schema`).
//! Nasceu no spike 001, e foi revisto para o produto.

#![forbid(unsafe_code)]
#![deny(
    clippy::indexing_slicing,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

pub use parser_api::ReadAt;
use parser_api::ReadError;
use std::collections::BTreeMap;

mod analyze;
mod btree;
mod carve;
mod old;
mod raw;
mod schema;
mod view;
mod wal;
pub mod wire;

pub use analyze::analyze;

/// O máximo que o SQLite aceita. Mais do que isto só numa base feita para esgotar a memória.
pub(crate) const MAX_COLUMNS: usize = 32_767;
/// Avisos de cada tipo por tabela. O resto conta-se em `WarningsSuppressed`.
const WARNINGS_PER_TABLE: u32 = 100;
const MAX_WARNINGS: u64 = 100_000;

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Um registo maior não se lê, e gera um aviso. Tem de caber três vezes na memória do módulo.
    pub max_record: usize,
    /// Trabalho para ler o que está vivo.
    pub max_steps: u64,
    /// Trabalho para recuperar. É à parte, para que uma base estragada não o gaste à custa do que está vivo.
    pub max_recovery_steps: u64,
    pub max_wal_frames: u32,
}

impl Limits {
    /// O trabalho cresce com o tamanho da entrada, e com mais nada.
    pub fn for_input(bytes: u64) -> Self {
        Limits {
            max_record: 4 << 20,
            max_steps: bytes.saturating_mul(32).saturating_add(100_000_000),
            max_recovery_steps: bytes.saturating_mul(64).saturating_add(200_000_000),
            max_wal_frames: 1_000_000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Origin {
    /// Viva e igual na base sem WAL.
    Live = b'L',
    /// Viva; não estava assim na base sem o WAL. Se o WAL refez a tabela, são todas.
    WalOnly = b'W',
    /// Viva; o WAL alterou o conteúdo.
    WalModified = b'M',
    /// Não viva: versão da base substituída ou apagada pelo WAL.
    Superseded = b'S',
    /// Recuperada de espaço livre. Pode ser uma cópia antiga de uma linha que ainda está viva: o SQLite
    /// muda as linhas de página sem limpar o sítio onde estavam.
    Recovered = b'R',
}

/// Onde estava a versão antiga de uma página de onde veio uma linha recuperada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Place {
    /// Na própria base, mas o WAL tem outra no lugar dela, ou cortou-a.
    BaseReplaced = b'B',
    /// No WAL, e já substituída por outra, ou de uma utilização anterior dele.
    WalOld = b'O',
    /// No WAL, mas o telefone não a chegou a confirmar.
    WalUncommitted = b'U',
    /// No `-journal`: como era antes de uma alteração.
    Journal = b'J',
}

impl Place {
    /// O nome fica guardado com os resultados: não muda.
    pub const fn code(self) -> &'static str {
        match self {
            Self::BaseReplaced => "BASE_REPLACED",
            Self::WalOld => "WAL_OLD",
            Self::WalUncommitted => "WAL_UNCOMMITTED",
            Self::Journal => "JOURNAL",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Version {
    pub place: Place,
    /// Onde começa a página, no ficheiro em que está.
    pub offset: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Warn {
    /// Os números fazem parte do formato de saída: não se reutilizam nem se trocam.
    BadHeader = 1,
    PageUnreadable,
    PageRevisited,
    BadPageType,
    BadCell,
    CellsOverlap,
    OverflowBroken,
    RecordTooLarge,
    BadRecord,
    TooDeep,
    SchemaNotInterpreted,
    VirtualTableSkipped,
    WalHeaderInvalid,
    WalUncommittedFrames,
    WalInvalidTail,
    WalTooManyFrames,
    FreelistBroken,
    PagesUnaccounted,
    /// A leitura parou antes do fim: podem faltar linhas vivas.
    BudgetExhausted,
    BaseViewUnreadable,
    RowidDisorder,
    /// Linhas a mais para comparar: as antigas desta tabela não se mostram, e algumas iguais podem vir
    /// como só do WAL.
    WalLabelLimit,
    /// A recuperação parou antes do fim. As linhas vivas não são afetadas.
    RecoveryBudgetExhausted,
    SchemaTooLarge,
    /// Avisos desta tabela que não se mostram, por serem muitos.
    WarningsSuppressed,
    /// Versões anteriores de páginas, no WAL ou no `-journal`, onde não se procurou, por serem muitas.
    WalOldFrames,
    /// O mesmo, com páginas da base que o WAL substituiu.
    BasePagesReplaced,
    /// Bytes depois do fim da base, que o SQLite ignora e onde não se procurou nada.
    BytesAfterEnd,
    /// O registo tem mais valores do que a tabela tem colunas: os que sobram não se mostram.
    ExtraValues,
    /// O WAL tem alterações desta utilização que não se conseguem ler: podem faltar as mais recentes.
    WalBroken,
    /// Uma property list que não se percebe, no todo ou a partir de certo sítio.
    PlistBroken,
    /// O `-journal`, ou uma parte dele, não se percebe, e não se procurou ali.
    JournalUnreadable,
    /// O `-journal` tem uma alteração que pode não ter chegado ao fim: a base pode ter linhas que ela ia desfazer, e faltar-lhe
    /// outras, que estão entre as do `-journal`.
    JournalHot,
    /// Não se conseguiu ler esta imagem do cofre. Nos avisos das imagens, a página é o número dela.
    ImageUnreadable,
    /// Uma imagem cortada ou estragada, no todo ou numa parte.
    ImageBroken,
    /// Não é de nenhum formato de imagem que se saiba ler, apesar do nome.
    ImageUnknown,
    /// Um ficheiro de texto maior do que o leitor aguenta: não se leu nada.
    FileTooLarge,
    /// Como `PlistBroken`, para JSON e para XML.
    JsonBroken,
    XmlBroken,
    /// O texto não está na codificação que diz, ou em nenhuma que se conheça: podem faltar letras.
    TextEncoding,
    /// A resposta do telefone não se percebe, no todo ou a partir da linha indicada.
    ContentBroken,
    /// Nesta linha há um texto que imita outra, ou um valor que não é o que devia: os limites podem não ser
    /// os certos.
    ContentAmbiguous,
    /// O telefone escreveu também erros, ou a resposta foi cortada: pode faltar alguma coisa.
    ContentIncomplete,
    /// Não se conseguiu ler este ficheiro do cofre. A página é o número dele.
    FileUnreadable,
    /// Um documento de que não se leu tudo, por ter chegado ao seu limite. A página é o número dele.
    DocumentCut,
    /// Um documento, ou um ZIP, estragado numa parte ou que se contradiz.
    DocumentDamaged,
}

/// O que falta, quando há um aviso.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Normal numa base em uso: diz onde não se procurou.
    Note,
    /// Podem faltar linhas apagadas, ou nomes, mas as vivas estão cá todas.
    MayMiss,
    /// Podem faltar linhas vivas: uma recuperada pode ser uma delas.
    MayMissLive,
}

/// Os números de [`Warn`], por ordem, e o nome de cada um para quem os guarda.
const WARNINGS: &[(Warn, &str)] = &[
    (Warn::BadHeader, "BAD_HEADER"),
    (Warn::PageUnreadable, "PAGE_UNREADABLE"),
    (Warn::PageRevisited, "PAGE_REVISITED"),
    (Warn::BadPageType, "BAD_PAGE_TYPE"),
    (Warn::BadCell, "BAD_CELL"),
    (Warn::CellsOverlap, "CELLS_OVERLAP"),
    (Warn::OverflowBroken, "OVERFLOW_BROKEN"),
    (Warn::RecordTooLarge, "RECORD_TOO_LARGE"),
    (Warn::BadRecord, "BAD_RECORD"),
    (Warn::TooDeep, "TOO_DEEP"),
    (Warn::SchemaNotInterpreted, "SCHEMA_NOT_INTERPRETED"),
    (Warn::VirtualTableSkipped, "VIRTUAL_TABLE_SKIPPED"),
    (Warn::WalHeaderInvalid, "WAL_HEADER_INVALID"),
    (Warn::WalUncommittedFrames, "WAL_UNCOMMITTED_FRAMES"),
    (Warn::WalInvalidTail, "WAL_INVALID_TAIL"),
    (Warn::WalTooManyFrames, "WAL_TOO_MANY_FRAMES"),
    (Warn::FreelistBroken, "FREELIST_BROKEN"),
    (Warn::PagesUnaccounted, "PAGES_UNACCOUNTED"),
    (Warn::BudgetExhausted, "BUDGET_EXHAUSTED"),
    (Warn::BaseViewUnreadable, "BASE_VIEW_UNREADABLE"),
    (Warn::RowidDisorder, "ROWID_DISORDER"),
    (Warn::WalLabelLimit, "WAL_LABEL_LIMIT"),
    (Warn::RecoveryBudgetExhausted, "RECOVERY_BUDGET_EXHAUSTED"),
    (Warn::SchemaTooLarge, "SCHEMA_TOO_LARGE"),
    (Warn::WarningsSuppressed, "WARNINGS_SUPPRESSED"),
    (Warn::WalOldFrames, "WAL_OLD_FRAMES"),
    (Warn::BasePagesReplaced, "BASE_PAGES_REPLACED"),
    (Warn::BytesAfterEnd, "BYTES_AFTER_END"),
    (Warn::ExtraValues, "EXTRA_VALUES"),
    (Warn::WalBroken, "WAL_BROKEN"),
    (Warn::PlistBroken, "PLIST_BROKEN"),
    (Warn::JournalUnreadable, "JOURNAL_UNREADABLE"),
    (Warn::JournalHot, "JOURNAL_HOT"),
    (Warn::ImageUnreadable, "IMAGE_UNREADABLE"),
    (Warn::ImageBroken, "IMAGE_BROKEN"),
    (Warn::ImageUnknown, "IMAGE_UNKNOWN"),
    (Warn::FileTooLarge, "FILE_TOO_LARGE"),
    (Warn::JsonBroken, "JSON_BROKEN"),
    (Warn::XmlBroken, "XML_BROKEN"),
    (Warn::TextEncoding, "TEXT_ENCODING"),
    (Warn::ContentBroken, "CONTENT_BROKEN"),
    (Warn::ContentAmbiguous, "CONTENT_AMBIGUOUS"),
    (Warn::ContentIncomplete, "CONTENT_INCOMPLETE"),
    (Warn::FileUnreadable, "FILE_UNREADABLE"),
    (Warn::DocumentCut, "DOCUMENT_CUT"),
    (Warn::DocumentDamaged, "DOCUMENT_DAMAGED"),
];

impl Warn {
    /// `None` se o número não for de nenhum aviso.
    pub fn from_number(number: u8) -> Option<Self> {
        let index = usize::from(number).checked_sub(1)?;
        WARNINGS.get(index).map(|(warning, _)| *warning)
    }

    /// O que um aviso guardado quer dizer. Um que não se conhece é o pior.
    pub fn severity(code: &str) -> Severity {
        let found = WARNINGS.iter().find(|(_, known)| *known == code);
        found.map_or(Severity::MayMissLive, |(warning, _)| match warning {
            Warn::WalInvalidTail
            | Warn::WalUncommittedFrames
            | Warn::VirtualTableSkipped
            | Warn::BytesAfterEnd
            | Warn::WarningsSuppressed => Severity::Note,
            Warn::SchemaNotInterpreted
            | Warn::SchemaTooLarge
            | Warn::FreelistBroken
            | Warn::BaseViewUnreadable
            | Warn::WalLabelLimit
            | Warn::RecoveryBudgetExhausted
            | Warn::WalOldFrames
            | Warn::BasePagesReplaced
            | Warn::JournalUnreadable
            | Warn::ExtraValues
            | Warn::TextEncoding => Severity::MayMiss,
            _ => Severity::MayMissLive,
        })
    }

    /// O nome fica guardado com os resultados: não muda.
    pub fn code(self) -> &'static str {
        let index = (self as usize).wrapping_sub(1);
        WARNINGS.get(index).map_or("", |(_, code)| code)
    }
}

impl Origin {
    /// O nome fica guardado com os resultados: não muda.
    pub const fn code(self) -> &'static str {
        match self {
            Self::Live => "LIVE",
            Self::WalOnly => "WAL_ONLY",
            Self::WalModified => "WAL_MODIFIED",
            Self::Superseded => "SUPERSEDED",
            Self::Recovered => "RECOVERED",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Meta {
    pub origin: Origin,
    /// O número que `Sink::table` deu. `None` numa linha recuperada que não serve em nenhuma tabela, ou em
    /// mais do que uma: não se escolhe. Numa recuperada, a tabela é sempre uma dedução pela forma: se a
    /// tabela verdadeira já não existir, pode ser outra igual.
    pub table: Option<u32>,
    pub rowid: Option<i64>,
    pub page: u32,
    pub offset: u16,
    pub truncated: bool,
    /// Só numa recuperada: a versão antiga da página onde estava. `None` se está na base.
    pub version: Option<Version>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value<'a> {
    Null,
    Int(i64),
    Real(f64),
    /// Texto em UTF-8, ou os bytes de origem, se não forem UTF-8 válido.
    Text(std::borrow::Cow<'a, [u8]>),
    Blob(&'a [u8]),
    /// Coluna declarada mas não gravada no registo, ou que ficou na parte que falta de uma linha truncada.
    Absent,
}

/// Uma declaração de tabela. Os números começam em zero e seguem a ordem em que aparecem.
pub struct Table<'a> {
    pub name: &'a str,
    /// Como a tabela era antes do WAL, quando já não é igual: só as linhas `Superseded` e `Recovered`
    /// a usam.
    pub previous: bool,
    /// `None` se não se percebeu a declaração: os valores saem então pela ordem em que estão gravados.
    pub columns: Option<&'a mut dyn Iterator<Item = &'a str>>,
}

pub trait Sink {
    /// Todas as tabelas vêm antes de todas as linhas.
    fn table(&mut self, table: Table<'_>);
    fn row(&mut self, meta: &Meta, values: &mut dyn Iterator<Item = Value<'_>>);
    fn warn(&mut self, kind: Warn, table: Option<u32>, page: u32, detail: u64);
    /// Sempre no fim. Sem ele, a análise foi cortada.
    fn end(&mut self, summary: &Summary);
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summary {
    pub page_size: u32,
    pub pages: u32,
    pub rows: u64,
    pub warnings: u64,
    /// Dos `warnings`, os que não se mostraram um a um.
    pub suppressed: u64,
    pub wal_frames_applied: u32,
    pub wal_frames_ignored: u32,
}

pub(crate) struct Ctx<'s, S: Sink> {
    pub sink: &'s mut S,
    steps: u64,
    recovery: u64,
    pub limits: Limits,
    pub sum: Summary,
    pub known: old::Known,
    table: Option<u32>,
    seen: BTreeMap<u8, u32>,
    hidden: u64,
}

impl<'s, S: Sink> Ctx<'s, S> {
    pub fn new(sink: &'s mut S, limits: Limits) -> Self {
        Ctx {
            sink,
            steps: limits.max_steps,
            recovery: limits.max_recovery_steps,
            limits,
            sum: Summary::default(),
            known: old::Known::default(),
            table: None,
            seen: BTreeMap::new(),
            hidden: 0,
        }
    }

    /// `false` quando o trabalho acabou. O aviso sai uma só vez.
    pub fn step(&mut self, n: u64) -> bool {
        let done = self.steps == 0;
        self.steps = self.steps.saturating_sub(n);
        if self.steps == 0 && !done {
            self.warn(Warn::BudgetExhausted, 0, 0);
        }
        self.steps > 0
    }

    pub fn recovery_step(&mut self, n: u64) -> bool {
        let done = self.recovery == 0;
        self.recovery = self.recovery.saturating_sub(n);
        if self.recovery == 0 && !done {
            self.warn(Warn::RecoveryBudgetExhausted, 0, 0);
        }
        self.recovery > 0
    }

    pub fn recovery_left(&self) -> u64 {
        self.recovery
    }

    /// Os avisos que se seguem são desta tabela, e têm o seu próprio limite: o que se passa numa tabela
    /// não esconde o que se passa noutra.
    pub fn enter(&mut self, table: Option<u32>) {
        if self.hidden > 0 {
            self.sink
                .warn(Warn::WarningsSuppressed, self.table, 0, self.hidden);
        }
        self.hidden = 0;
        self.seen.clear();
        self.table = table;
    }

    pub fn warn(&mut self, kind: Warn, page: u32, detail: u64) {
        // Numa página que já não conta, não falta nada do que está vivo.
        if kind == Warn::CellsOverlap && self.known.is_old() {
            return;
        }
        self.sum.warnings += 1;
        let seen = self.seen.entry(kind as u8).or_default();
        *seen = seen.saturating_add(1);
        let shown = self.sum.warnings - self.sum.suppressed;
        // Os que saem uma só vez, e dizem que falta alguma coisa, nunca se escondem. Nem o primeiro de
        // cada tipo: o que se esconde não diz nada de novo.
        let once = matches!(
            kind,
            Warn::BudgetExhausted | Warn::RecoveryBudgetExhausted | Warn::PagesUnaccounted
        );
        if once || *seen == 1 || (*seen <= WARNINGS_PER_TABLE && shown <= MAX_WARNINGS) {
            self.sink.warn(kind, self.table, page, detail);
        } else {
            self.hidden += 1;
            self.sum.suppressed += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_warning_has_its_number_and_a_name_of_its_own() {
        let mut codes = std::collections::BTreeSet::new();
        for (index, (warning, code)) in WARNINGS.iter().enumerate() {
            assert_eq!(*warning as usize, index + 1);
            assert_eq!(Warn::from_number(*warning as u8), Some(*warning));
            assert!(warning.code() == *code && codes.insert(code));
        }
        assert_eq!(Warn::severity("WAL_INVALID_TAIL"), Severity::Note);
        assert_eq!(Warn::severity("EXTRA_VALUES"), Severity::MayMiss);
        assert_eq!(Warn::severity("BAD_CELL"), Severity::MayMissLive);
        assert_eq!(Warn::severity("NEW_ONE"), Severity::MayMissLive);
        assert_eq!(Warn::from_number(0), None);
        assert_eq!(Warn::from_number(WARNINGS.len() as u8 + 1), None);
        assert_eq!(
            WARNINGS.last().map(|last| last.0),
            Some(Warn::DocumentDamaged)
        );
    }
}
