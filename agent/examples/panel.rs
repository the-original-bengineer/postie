//! For trials without a Mac: asks the Claude Code on this machine as the panel does, and prints what comes. usage: panel <claude> <bridge> <folder with the mail> <question>
use agent::claude::{Question, Stop, ask};

fn main() {
    let mut words = std::env::args().skip(1);
    let mut next = || words.next().expect("four words");
    let (program, bridge, dir) = (next(), next(), next());
    let question = Question { program: program.into(), at: std::path::Path::new(&dir).join("claude"), app: (bridge, vec![dir]), session: None, reach: Default::default(), taste: Default::default(), text: next() };
    ask(&question, &Stop::default(), |said| println!("{said:?}"));
}
