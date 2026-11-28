//! The app's log: standard error and `log.txt` beside the program (the one way to read what happened on a TV).
pub fn log(line: &str) {
    use std::io::Write;
    eprintln!("nebula-native: {line}");
    // Opened once and kept: a line is often written from the frame's own thread, and opening the file on the TV's
    // flash for each one (a player's first seconds write dozens) was time taken from frames.
    static FILE: std::sync::Mutex<Option<std::fs::File>> = std::sync::Mutex::new(None);
    let mut held = FILE.lock().unwrap_or_else(|e| e.into_inner());
    if held.is_none() {
        let path = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("log.txt")));
        // The log holds one session: a television has no other way to empty it, and nothing in it should outlive its
        // use. Started afresh at the first line (deleting it at start lost every line written before that).
        *held = path.and_then(|p| std::fs::OpenOptions::new().create(true).write(true).truncate(true).open(p).ok());
    }
    if let Some(f) = held.as_mut() {
        let _ = writeln!(f, "{line}");
    }
}
