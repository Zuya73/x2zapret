use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
pub struct Context {
    pub data: PathBuf,
    pub bundle: PathBuf,
    pub cancel: Arc<AtomicBool>,
    pub confirmed: bool,
}
impl Context {
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}
pub type Report = Result<String, String>;
// (action ID, Russian caption, requires confirmation)
pub type Action = (&'static str, &'static str, bool);
