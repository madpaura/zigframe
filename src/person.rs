//! Finds the person in a camera picture.
use crate::effects::Mask;
use crate::media::View;

#[derive(Default)]
pub struct Finder {}
impl Finder {
    pub fn mask(&mut self, _: &View) -> Option<Mask> {
        None
    }
}
