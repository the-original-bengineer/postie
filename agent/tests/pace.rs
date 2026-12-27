//! How long the lists take that are worked out from the words of a mail. `cargo test --release -p agent --test pace -- --ignored --nocapture`
use std::time::Instant;

use agent::needs::{self, Needs};
use agent::promises::Promises;
use engine::firms::Clients;
use engine::index::INBOX;
use engine::papers;
use engine::store::Store;
use engine::when;

#[test]
#[ignore = "it measures, and takes a while"]
fn how_long_the_lists_take() {
    let dir = std::env::temp_dir().join(format!("agent-pace-{}", std::process::id()));
    sample::fill(&dir, 20_000, when::now()).unwrap();
    let store = Store::open(&dir.join("mail.db")).unwrap();
    let (mut index, notes, now) = (store.load(false).unwrap(), needs::notes(&dir), when::now());
    let (mut all, mut promised, mut clients) = (Needs::default(), Promises::default(), Clients::default());
    let ms = |since: Instant| since.elapsed().as_secs_f64() * 1000.0;
    let lately = (0..index.len() as u32).filter(|mail| index.flags(*mail) & INBOX != 0 && index.date(*mail) + 30 * 86_400 > now).count();
    for round in ["the first time", "after that"] {
        let since = Instant::now();
        let needs = all.rows(&store, &mut index, &notes, None, now).unwrap().len();
        let took = ms(since);
        let rests = all.rests(&store, &mut index, &notes, None, now).unwrap().len();
        let since = Instant::now();
        let open = promised.open(&store, &index, &dir, now).unwrap().len();
        println!("{round}: {lately} mails of the last month in the Inbox, {needs} need the person and {rests} do not, {took:.0} ms; {open} promises, {:.0} ms", ms(since));
        let since = Instant::now();
        let quiet = clients.quiet(&store, &index, now).unwrap().len();
        let (firms, took) = (clients.all(&store, &index, now).unwrap(), ms(since));
        let since = Instant::now();
        let shelves = papers::all(&store, &firms).unwrap();
        println!("  {} clients, {quiet} of them quiet, {took:.0} ms; {} documents with {} companies and people, {:.0} ms", firms.len(), shelves.iter().map(|shelf| shelf.works.len()).sum::<usize>(), shelves.len(), ms(since));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
