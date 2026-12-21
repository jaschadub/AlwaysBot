//! Stand-in for external programs used by the brain and desktop tests.
use std::{env, io, process, thread, time::Duration};

fn main() {
    let mut args = env::args().skip(1);
    match args.next().unwrap().as_str() {
        "print" => print!("{}", args.next().unwrap()),
        "copy" => {
            let mut file = std::fs::File::create(args.next().unwrap()).unwrap();
            io::copy(&mut io::stdin(), &mut file).unwrap();
        }
        "selection" => print!("{}", "selected\n".repeat(12_000)),
        "sleep" => thread::sleep(Duration::from_secs(30)),
        "fail" => {
            eprintln!("boom");
            process::exit(3);
        }
        mode => panic!("unknown test mode {mode}", mode = mode),
    }
}
