//! As imagens parecidas de um caso: resumir as que faltam, em lotes, e procurar as que estão perto de uma.
//!
//! «Parecida» nunca é «a mesma»: isso só o SHA-256 o diz. As que não se compararam contam-se e dizem-se.

use domain_processing::likeness::{ALGORITHM, LIMIT};
use parser_sqlite::wire::{Layout, Owned};
use storage_sqlite::{CaseDb, Likeness, SimilarImage, Untried};

use super::{
    Core, Work,
    artifacts::{content, each_batch},
    cases::change_error,
};
use crate::command::{
    CommandError, CommandErrorCode, NotComparedView, SimilarImageView, SimilarInput, SimilarView,
};

/// Imagens de cada vez no ecrã.
const PAGE: usize = 50;

/// O que o worker pode dizer de cada uma.
const STATES: [&str; 7] = [
    "READ",
    "FLAT",
    "UNSUPPORTED",
    "DAMAGED",
    "TOO_LARGE",
    "FAILED",
    "UNREADABLE",
];

impl Core {
    /// Uma página das imagens parecidas com uma, e quantas do caso não se compararam.
    pub(super) fn similar_images(
        &self,
        work: &mut Work,
        input: &SimilarInput,
    ) -> Result<SimilarView, CommandError> {
        let db = self.db(&mut work.db)?;
        let case = self.open_case(db, &input.case_id)?;
        let skip = input.skip as usize;
        let page = case
            .file
            .similar_images(ALGORITHM, &input.object_id, LIMIT, skip, PAGE)
            .map_err(change_error)?;
        let page = page.ok_or(CommandErrorCode::NothingToAnalyse)?;
        let mut view = SimilarView {
            state: page.state,
            compared: page.compared,
            missing: None,
            limit: LIMIT,
            total: page.total,
            images: page.images.into_iter().map(view).collect(),
        };
        // Contar demora mais do que comparar, e nas outras páginas já se sabe.
        if skip == 0 {
            let totals = case.file.likeness_totals(ALGORITHM, &input.object_id);
            let totals = totals.map_err(change_error)?;
            let count = |among: &[&str]| {
                let states = totals.states.iter();
                let found = states.filter(|(state, _)| among.contains(&&**state));
                found.map(|(_, count)| count).sum()
            };
            // Se a escolhida tem resumo, já se contaram ao comparar, e da mesma maneira em todas as páginas.
            if view.state.as_deref() != Some("READ") {
                view.compared = count(&["READ"]);
            }
            view.missing = Some(NotComparedView {
                flat: count(&["FLAT"]),
                unsupported: count(&["UNSUPPORTED"]),
                failed: count(&["DAMAGED", "TOO_LARGE", "FAILED"]),
                pending: totals.pending,
                unreadable: totals.unreadable,
                no_key: totals.keyless,
                unidentified: totals.unidentified,
            });
            if view.state.is_none() {
                view.state = match totals.chosen {
                    Untried::Pending => None,
                    Untried::NoKey => Some("NO_KEY".to_owned()),
                    Untried::NotAnImage => Some("NOT_AN_IMAGE".to_owned()),
                };
            }
        }
        Ok(view)
    }
}

fn view(image: SimilarImage) -> SimilarImageView {
    SimilarImageView {
        object_id: image.object_id,
        path: image.path,
        original: image.original,
        session_id: image.session_id,
        source: image.source,
        imported_at: image.imported_at,
        distance: image.distance,
        identical: image.identical,
    }
}

/// Guarda os resumos que uma análise deixou nas linhas dela, e que a aplicação não chegou a tirar de lá porque a mataram.
/// Uma que falhe não impede as outras; devolve o último erro. O parser tem a versão do programa.
pub(super) fn recover(file: &mut CaseDb) -> Result<(), CommandError> {
    let left = file.likeness_left(ALGORITHM, env!("CARGO_PKG_VERSION"));
    let mut result = Ok(());
    for id in left.map_err(change_error)? {
        if let Err(error) = recover_one(file, &id) {
            result = Err(error);
        }
    }
    result
}

fn recover_one(file: &mut CaseDb, id: &str) -> Result<(), CommandError> {
    let layouts = file.table_layouts(id).map_err(change_error)?;
    let layouts = layouts.into_iter().map(|(name, _)| Layout {
        name,
        previous: false,
        columns: None,
    });
    derive(file, id, &layouts.collect::<Vec<_>>())
}

/// Guarda o resumo de cada imagem que o worker viu, a seguir às que já estejam guardadas. As que ele não chegou a ver
/// ficam por resumir. Cada linha está completa por si: também servem as de uma análise que não chegou ao fim.
pub(super) fn derive(file: &mut CaseDb, id: &str, layouts: &[Layout]) -> Result<(), CommandError> {
    let Some(table) = layouts.iter().position(|layout| layout.name == "likeness") else {
        return Ok(());
    };
    let mut next = file.likeness_next(id).map_err(change_error)?;
    each_batch(file, id, table, false, |file, rows| {
        let mut found = Vec::with_capacity(rows.len());
        for row in rows {
            let read = read(&content(&row)?);
            // Uma linha por imagem, pela ordem delas: a segunda da mesma não conta.
            if let Some((position, image)) = read.filter(|(position, _)| *position >= next) {
                next = position.saturating_add(1);
                found.push((position, image));
            }
        }
        file.add_likeness(id, ALGORITHM, &found)
            .map_err(change_error)
    })
}

/// O lugar da imagem e o seu resumo. `None` se não for o que o worker pode dizer: não se guarda.
fn read(values: &[Owned]) -> Option<(u32, Likeness)> {
    let [Owned::Int(number), Owned::Text(state), hash] = values else {
        return None;
    };
    // Contam-se a partir de 1.
    let position = u32::try_from(number.checked_sub(1)?).ok()?;
    let state = STATES.iter().find(|one| one.as_bytes() == &**state)?;
    let hash = match hash {
        Owned::Null => None,
        Owned::Int(hash) => Some(hash.cast_unsigned()),
        _ => return None,
    };
    let agrees = hash.is_some() == (*state == "READ");
    agrees.then_some((position, Likeness { state, hash }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_worker_can_say_is_kept() {
        let text = |text: &str| Owned::Text(text.into());
        let hash = Owned::Int(-1);
        let known = read(&[Owned::Int(1), text("READ"), hash.clone()]).unwrap();
        assert_eq!((known.0, known.1.hash), (0, Some(u64::MAX)));
        let flat = read(&[Owned::Int(3), text("FLAT"), Owned::Null]).unwrap();
        assert_eq!((flat.0, flat.1.state, flat.1.hash), (2, "FLAT", None));
        for bad in [
            vec![Owned::Int(0), text("READ"), hash.clone()],
            vec![Owned::Int(1 << 40), text("READ"), hash.clone()],
            vec![Owned::Int(1), text("READ"), Owned::Null],
            vec![Owned::Int(1), text("FLAT"), hash.clone()],
            vec![Owned::Int(1), text("SAME"), Owned::Null],
            vec![Owned::Int(1), text("READ"), text("1")],
            vec![Owned::Int(1), text("READ")],
        ] {
            assert_eq!(read(&bad), None, "{bad:?}");
        }
    }
}
