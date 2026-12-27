//! File names that carry the app's name. Up to 0.6 the app was called Zipreel; what it left behind keeps working.
use std::path::{Path, PathBuf};

const OLD: &str = "zipreel";
/// The endings of a project file, the present one first.
const PROJECT: [&str; 2] = ["zigframe", OLD];

/// Where settings, themes and backgrounds live. A folder from before the new name stays in use, because projects
/// point at pictures in it.
pub fn config() -> Option<PathBuf> {
    Some(pick(&dirs::config_dir()?, "zigframe", OLD))
}
/// Where recordings go unless the user chose a folder.
pub fn videos(base: &Path) -> PathBuf {
    pick(base, "Zigframe", "Zipreel")
}
fn pick(base: &Path, new: &str, old: &str) -> PathBuf {
    let (n, o) = (base.join(new), base.join(old));
    if !n.exists() && o.is_dir() { o } else { n }
}
/// The project file in a recording's folder, whether or not it is there yet.
pub fn project(dir: &Path) -> PathBuf {
    let old = dir.join("project.zipreel");
    if old.exists() || crate::ui::draft(&old).exists() { old } else { dir.join("project.zigframe") }
}
/// Whether there is still something to open: a project, its unsaved changes, or a recording without a project yet.
pub fn is_there(f: &Path) -> bool {
    f.exists() || crate::ui::draft(f).exists() || f.with_file_name("recording.json").exists()
}
pub fn is_project(f: &Path) -> bool {
    f.extension().is_some_and(|e| PROJECT.iter().any(|p| e == *p))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_names_keep_working() {
        let d = std::env::temp_dir().join(format!("zigframe-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(project(&d), d.join("project.zigframe"));
        assert!(!is_there(&project(&d)));
        std::fs::write(d.join("recording.json"), "").unwrap();
        assert!(is_there(&project(&d)));
        std::fs::remove_file(d.join("recording.json")).unwrap();
        std::fs::write(d.join("project.zipreel.unsaved"), "").unwrap();
        assert_eq!(project(&d), d.join("project.zipreel"));
        assert!(is_there(&project(&d)));
        assert!(is_project(Path::new("a.zipreel")) && is_project(Path::new("a.zigframe")) && !is_project(Path::new("a.mp4")));
        assert_eq!(videos(&d), d.join("Zigframe"));
        std::fs::create_dir(d.join("Zipreel")).unwrap();
        assert_eq!(videos(&d), d.join("Zipreel"));
        std::fs::create_dir(d.join("Zigframe")).unwrap();
        assert_eq!(videos(&d), d.join("Zigframe"));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
