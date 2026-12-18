mod application;
#[cfg(feature = "offline")]
mod offline;
mod online;
mod protocol;
mod session;
mod tui;

use std::{
    env,
    io::{self, Write},
    process::ExitCode,
};

const HELP: &str = r#"booru-cli --help | --version | session [--online] | tui [--online]
Interactive search and downloads: tui --online, or tui with --features offline.
Search yande.re, Danbooru or Gelbooru: cargo run --locked -p booru-cli -- session --online
Run locally: cargo run -p booru-cli --features offline -- session
Configure gelbooru in the desktop app first. Other sites are anonymous.
Online sessions save originals under downloads/ and metadata in metadata.sqlite3
in the application's data directory.
Read one JSON object per input line. Replies have version 1, id and result or
error; unsolicited snapshots have event and data. A request id is a string or
unsigned integer. EOF drains pending jobs and visible thumbnails, then exits.

Example requests (each line is a separate command):
{"id":1,"command":"site.open","site":"yande.re"}
{"id":2,"command":"ratings.get"}
{"id":3,"command":"ratings.set","ratings":"default"}
{"id":4,"command":"tags.suggest","prefix":"sk","limit":10}
{"id":5,"command":"posts.search","tags":["sky"],"page":1,"size":4}
{"id":6,"command":"thumbnails.visible","selections":[1]}
{"id":7,"command":"download.one","selection":1}
{"id":8,"command":"queue.add","selection":1}
{"id":9,"command":"queue.status"}
{"id":10,"command":"queue.cancel","job_id":1}
{"id":11,"command":"queue.retry","job_id":1}

Use queue.retry with job_id after the cancelled or failed snapshot.
Pass selections:[] to clear visibility. Use selection handles from the latest
successful search. Changing site or ratings also invalidates handles.
Ratings accept "default" or an array of lowercase rating names (including []).
The local sky catalogue supports yande.re, danbooru and gelbooru. Offline media and
metadata use the offline subdirectories of the application's data and cache.
"#;

#[tokio::main(flavor = "current_thread")]
async fn run_session(start: application::Start) -> Result<(), Box<dyn std::error::Error>> {
    use std::io::BufRead;
    let session = session::Session::new(start()?);
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    // A terminal read can block indefinitely. Do not tie it to the runtime's
    // blocking pool, which must join all readers even after stdout has failed.
    std::thread::Builder::new()
        .name("jsonl-input".into())
        .spawn(move || {
            for line in io::stdin().lock().split(b'\n') {
                let failed = line.is_err();
                if tx.blocking_send(line).is_err() || failed {
                    break;
                }
            }
        })?;
    session.run(rx, io::stdout().lock()).await?;
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let result: Result<(), Box<dyn std::error::Error>> = match args.as_slice() {
        [arg] if arg == "--help" => write!(io::stdout().lock(), "{HELP}").map_err(Into::into),
        [arg] if arg == "--version" => writeln!(
            io::stdout().lock(),
            "booru-cli {}",
            env!("CARGO_PKG_VERSION")
        )
        .map_err(Into::into),
        [arg, mode] if arg == "session" && mode == "--online" => run_session(online::application),
        #[cfg(feature = "offline")]
        [arg] if arg == "session" => run_session(offline::application),
        #[cfg(not(feature = "offline"))]
        [arg] if arg == "session" => Err(
            "use session --online or build with --features offline for the local catalogue".into(),
        ),
        [arg, mode] if arg == "tui" && mode == "--online" => tui::run(online::application),
        #[cfg(feature = "offline")]
        [arg] if arg == "tui" => tui::run(offline::application),
        #[cfg(not(feature = "offline"))]
        [arg] if arg == "tui" => {
            Err("use tui --online or build with --features offline for the local catalogue".into())
        }
        _ => Err("expected --help, --version, session [--online], or tui [--online]".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("booru-cli: {error}");
            ExitCode::FAILURE
        }
    }
}
