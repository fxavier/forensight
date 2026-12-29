//! Marcar registos e ficheiros, e escrever notas neles. São de quem examina, e nunca mudam a evidência nem as análises.
//!
//! Não ficam na custódia, que é da evidência: a tabela só cresce, e guarda quem mudou o quê e quando.

use storage_sqlite::{Bookmark, CaseDb, StorageError};

use super::{
    Core, Work,
    cases::{change_error, person},
};
use crate::command::{
    BookmarkFileInput, BookmarkInput, BookmarkView, CommandError, CommandErrorCode,
};

impl Core {
    /// Devolve a marca como ficou.
    pub(super) fn bookmark(
        &self,
        work: &mut Work,
        input: &BookmarkInput,
    ) -> Result<Option<BookmarkView>, CommandError> {
        let (id, marked) = (input.artifact_id, input.marked);
        self.mark(work, &input.case_id, marked, &input.note, |file, new| {
            file.bookmark(id, marked, new)
        })
    }

    /// O mesmo, num ficheiro selado.
    pub(super) fn bookmark_file(
        &self,
        work: &mut Work,
        input: &BookmarkFileInput,
    ) -> Result<Option<BookmarkView>, CommandError> {
        let (id, marked) = (&input.object_id, input.marked);
        self.mark(work, &input.case_id, marked, &input.note, |file, new| {
            file.bookmark_file(id, marked, new)
        })
    }

    /// Escreve a mudança em nome de quem tem a sessão.
    fn mark(
        &self,
        work: &mut Work,
        case_id: &str,
        marked: bool,
        note: &str,
        write: impl FnOnce(&mut CaseDb, &Bookmark) -> Result<(), StorageError>,
    ) -> Result<Option<BookmarkView>, CommandError> {
        let note = match note.trim() {
            "" => None,
            note => Some(domain_cases::note(note).ok_or(CommandErrorCode::InvalidNote)?),
        };
        let user_id = self.session()?.user_id;
        let db = self.db(&mut work.db)?;
        let mut case = self.open_case(db, case_id)?;
        let users = db.users()?;
        let user = users.iter().find(|user| user.id == user_id);
        let user = user.ok_or(CommandErrorCode::AccountChanged)?;
        let new = Bookmark {
            note,
            by_id: user_id,
            by_name: person(user),
            at: self
                .clock
                .now()
                .text()
                .ok_or(CommandErrorCode::InternalError)?,
        };
        write(&mut case.file, &new).map_err(change_error)?;
        Ok(marked.then(|| view(new)))
    }
}

pub(super) fn view(bookmark: Bookmark) -> BookmarkView {
    BookmarkView {
        note: bookmark.note,
        by: bookmark.by_name,
        at: bookmark.at,
    }
}
