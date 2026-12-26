//! Log simples em %APPDATA%\Luma\luma.log — mostra o que foi mandado para a
//! lâmpada e o que ela respondeu. Útil para achar problema sem o hardware.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::Mutex;

/// Arquivo e a última mensagem (repetições seguidas não são gravadas de novo).
static FILE: Mutex<(Option<File>, String)> = Mutex::new((None, String::new()));

pub fn init() {
    let path = crate::config::path().with_file_name("luma.log");
    let _ = std::fs::create_dir_all(path.parent().unwrap());
    // recomeça se passou de 1 MB
    let big = std::fs::metadata(&path).map(|m| m.len() > 1_000_000).unwrap_or(false);
    let f = OpenOptions::new()
        .create(true)
        .append(!big)
        .write(true)
        .truncate(big)
        .open(&path)
        .ok();
    FILE.lock().unwrap().0 = f;
    line(&format!("===== Luma {} started =====", env!("CARGO_PKG_VERSION")));
}

fn stamp() -> String {
    chrono::Local::now().format("%H:%M:%S%.3f").to_string()
}

pub fn line(msg: &str) {
    let mut guard = FILE.lock().unwrap();
    if guard.1 == msg {
        return;
    }
    guard.1 = msg.to_string();
    let text = format!("{} {}\n", stamp(), msg);
    #[cfg(debug_assertions)]
    eprint!("{text}");
    if let Some(f) = guard.0.as_mut() {
        let _ = f.write_all(text.as_bytes());
        let _ = f.flush();
    }
}

#[macro_export]
macro_rules! logf {
    ($($t:tt)*) => { $crate::log::line(&format!($($t)*)) };
}
