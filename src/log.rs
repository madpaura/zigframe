//! What went wrong and when, in a small text file that the user can look at or send along.
use std::io::Write;
use std::path::{Path, PathBuf};

const MOST: u64 = 200_000;

pub fn file() -> Option<PathBuf> {
    Some(crate::names::config()?.join("log.txt"))
}
pub fn line(s: &str) {
    // Tests must not write into the user's settings folder.
    if cfg!(test) {
        return;
    }
    if let Some(f) = file() {
        let _ = add(&f, s, MOST);
    }
}
fn add(f: &Path, s: &str, most: u64) -> std::io::Result<()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d)?;
    }
    if std::fs::metadata(f).is_ok_and(|m| m.len() > most) {
        // Keep the newer half.
        let old = String::from_utf8_lossy(&std::fs::read(f)?).into_owned();
        let half = old.char_indices().map(|c| c.0).find(|&i| i >= old.len() / 2).unwrap_or(0);
        std::fs::write(f, old[half..].split_once('\n').map_or("", |x| x.1))?;
    }
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    writeln!(std::fs::OpenOptions::new().create(true).append(true).open(f)?, "{now} {} {}", env!("CARGO_PKG_VERSION"), s.replace('\n', " "))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_log_stays_small() {
        let d = std::env::temp_dir().join(format!("zigframe-log-{}", std::process::id()));
        let f = d.join("log.txt");
        for i in 0..500 {
            super::add(&f, &format!("line {i} ä"), 4000).unwrap();
        }
        let s = std::fs::read_to_string(&f).unwrap();
        assert!(s.len() < 4100 && s.ends_with("line 499 ä\n") && s.starts_with("20"), "{s}");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
