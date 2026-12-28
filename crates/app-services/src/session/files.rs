//! O que é cada ficheiro da evidência, pelos bytes e não pelo nome.

use super::{Core, Work};
use crate::command::{CommandError, ImportInput};

impl Core {
    /// Começa a identificar os ficheiros de uma importação que ainda não se identificaram.
    pub(super) fn identify_files(
        &self,
        work: &mut Work,
        input: &ImportInput,
    ) -> Result<(), CommandError> {
        // Por fazer.
        self.start_analysis(work, &input.case_id, None, None, false, |_| Ok(None))
    }
}
