//! Formato do pacote exportado, partilhado com o verificador.

#![forbid(unsafe_code)]

mod report;

pub use report::{
    BrokenAt, Counts, ExcludedImport, Exclusion, ImportMethod, Incident, Limitation, Report,
    ReportAnchor, ReportAnchoring, ReportCase, ReportCustody, ReportEvent, ReportImport,
    ReportItem, ReportObject, ReportVerification, ReportVersion, ReportVoid, Software,
};
