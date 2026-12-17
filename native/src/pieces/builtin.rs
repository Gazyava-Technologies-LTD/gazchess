use super::{Artwork, Set};
use std::sync::{Arc, LazyLock};

#[path = "../../assets/pieces/glyphs.rs"]
mod glyphs;
use glyphs::{SETS, draw};

pub(super) fn get(id: &str) -> Option<Set> {
    static BUILTINS: LazyLock<[Set; 6]> = LazyLock::new(|| {
        SETS.map(|(style, name)| {
            Set(Arc::new(Artwork {
                name: name.into(),
                fragments: std::array::from_fn(|i| draw(style, i)),
                files: Vec::new(),
            }))
        })
    });
    let index = SETS.iter().position(|(key, _)| *key == id)?;
    Some(BUILTINS[index].clone())
}
