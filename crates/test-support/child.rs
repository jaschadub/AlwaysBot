//! Stand-in for external programs used by the brain and desktop tests.
use std::{env, fs, io, io::Write, path::Path, process, thread, time::Duration};

fn main() {
    let mut args = env::args().skip(1);
    match args.next().unwrap().as_str() {
        "agents" => print!(
            "{}",
            fs::read_to_string("agents.json").unwrap_or_else(|_| "[]".into())
        ),
        "claude" => claude(args.collect()),
        "print" => print!("{}", args.next().unwrap()),
        // Two parts of output, the second once the file `go` is there.
        "later" => {
            println!("{}", args.next().unwrap());
            io::stdout().flush().unwrap();
            while !Path::new("go").exists() {
                thread::sleep(Duration::from_millis(20));
            }
            println!("{}", args.next().unwrap());
        }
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

// Each conversation test runs in its own working directory. Reuse the
// compiled child instead of writing and immediately executing a shell script.
fn claude(args: Vec<String>) {
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("log")
        .unwrap();
    writeln!(log, "{}\n<<END>>", args.join(" ")).unwrap();
    if args.iter().any(|a| a == "--resume") && Path::new("gone").exists() {
        println!(
            r#"{{"type":"result","subtype":"error_during_execution","is_error":true,"errors":["No conversation found"],"startup_failure_reason":"resume_target_not_found"}}"#
        );
        process::exit(1);
    }
    if args.iter().any(|a| a == "--system-prompt-snapshot") && Path::new("old").exists() {
        eprintln!("error: unknown option '--system-prompt-snapshot'");
        process::exit(1);
    }
    println!(r#"{{"type":"result","subtype":"success","is_error":false,"result":"ok"}}"#);
}
