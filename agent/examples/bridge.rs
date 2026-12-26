//! For trials without a Mac: the agent's end of the line by itself, as the app is with `--agent`.
fn main() {
    let dir = std::env::args().nth(1).expect("the folder with the mail");
    let reach = std::env::args().skip_while(|word| word != agent::ONLY).nth(1).and_then(|name| agent::Reach::read(&name)).unwrap_or_default();
    agent::talk::run(dir.as_ref(), reach, std::io::stdin().lock(), std::io::stdout().lock()).expect("the agent hangs up in the end");
}
