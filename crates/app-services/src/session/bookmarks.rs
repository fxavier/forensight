//! Marcar registos e escrever notas neles. São de quem examina, e nunca mudam a evidência nem as análises.
//!
//! Não ficam na custódia, que é da evidência: a tabela só cresce, e guarda quem mudou o quê e quando.

use storage_sqlite::Bookmark;

use super::{
    Core, Work,
    cases::{change_error, person},
};
use crate::command::{BookmarkInput, BookmarkView, CommandError, CommandErrorCode};

impl Core {
    /// Devolve a marca como ficou.
    pub(super) fn bookmark(
        &self,
        work: &mut Work,
        input: &BookmarkInput,
    ) -> Result<Option<BookmarkView>, CommandError> {
        let note = match input.note.trim() {
            "" => None,
            note => Some(domain_cases::note(note).ok_or(CommandErrorCode::InvalidNote)?),
        };
        let user_id = self.session()?.user_id;
        let db = self.db(&mut work.db)?;
        let mut case = self.open_case(db, &input.case_id)?;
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
        let changed = case.file.bookmark(input.artifact_id, input.marked, &new);
        changed.map_err(change_error)?;
        Ok(input.marked.then(|| view(new)))
    }
}

pub(super) fn view(bookmark: Bookmark) -> BookmarkView {
    BookmarkView {
        note: bookmark.note,
        by: bookmark.by_name,
        at: bookmark.at,
    }
}
