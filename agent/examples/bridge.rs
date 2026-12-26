//! For trials without a Mac: the agent's end of the line by itself, as the app is with `--agent`.
fn main() {
    let dir = std::env::args().nth(1).expect("the folder with the mail");
    agent::talk::run(dir.as_ref(), std::io::stdin().lock(), std::io::stdout().lock()).expect("the agent hangs up in the end");
}
