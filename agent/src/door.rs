//! The way from an agent's program into the running app: a socket in the folder with the mail, which only this person's programs can open. Each line is
//! a call, and each gets one line back.
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use crate::App;
use crate::desk::Desk;

/// A call that is longer than this is none.
pub const LONGEST: u64 = 4 << 20;

pub fn path(dir: &Path) -> PathBuf {
    dir.join("agent.sock")
}

/// Lets agents in from now on. Only one program at a time has the folder, so a socket that is there already is left over from one that ended.
pub fn open(dir: &Path, app: Arc<dyn App>) -> io::Result<()> {
    let path = path(dir);
    match std::fs::remove_file(&path) {
        Err(trouble) if trouble.kind() != io::ErrorKind::NotFound => return Err(trouble),
        _ => {}
    }
    let door = UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    let dir = dir.to_path_buf();
    thread::Builder::new().name("agents".into()).spawn(move || {
        for guest in door.incoming() {
            let Ok(guest) = guest else {
                // Too many files are open, for one. That passes.
                thread::sleep(Duration::from_millis(200));
                continue;
            };
            let (dir, app) = (dir.clone(), app.clone());
            let _ = thread::Builder::new().name("agent".into()).spawn(move || serve(&guest, &dir, app));
        }
    })?;
    Ok(())
}

fn serve(guest: &UnixStream, dir: &Path, app: Arc<dyn App>) -> io::Result<()> {
    let mut lines = BufReader::new(guest);
    let mut desk = None;
    loop {
        let mut line = String::new();
        if (&mut lines).take(LONGEST).read_line(&mut line)? == 0 {
            return Ok(());
        }
        if !line.ends_with('\n') {
            return Ok(());
        }
        let call: Value = serde_json::from_str(&line).unwrap_or_default();
        if desk.is_none() {
            desk = Some(Desk::open(dir, app.clone()));
        }
        let answer = match &desk {
            Some(Ok(desk)) => desk.call(call["tool"].as_str().unwrap_or_default(), &call["given"], call["alone"] == true),
            Some(Err(trouble)) => Err(trouble.clone()),
            None => unreachable!("opened above"),
        };
        if matches!(desk, Some(Err(_))) {
            desk = None;
        }
        let answer = match answer {
            Ok(answer) => json!({ "ok": answer }),
            Err(trouble) => json!({ "no": trouble }),
        };
        (&mut &*guest).write_all(format!("{answer}\n").as_bytes())?;
    }
}
