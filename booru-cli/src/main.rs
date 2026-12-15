#[cfg(feature = "offline")]
mod offline;
#[cfg(feature = "offline")]
mod protocol;
#[cfg(feature = "offline")]
mod session;

use std::{
    env,
    io::{self, Write},
    process::ExitCode,
};

const HELP: &str = r#"booru-cli --help | --version | session
Run locally: cargo run -p booru-cli --features offline -- session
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

Use queue.retry with job_id after the cancelled or failed snapshot.
Pass selections:[] to clear visibility. Use selection handles from the latest
successful search. Changing site or ratings also invalidates handles.
Ratings accept "default" or an array of lowercase rating names (including []).
The local sky catalogue supports yande.re and danbooru. Offline media and
metadata use the offline subdirectories of the application's data and cache.
"#;

#[cfg(feature = "offline")]
async fn run_session() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::BufRead;
    let session = offline::session()?;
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

#[cfg(not(feature = "offline"))]
async fn run_session() -> Result<(), Box<dyn std::error::Error>> {
    Err(
        "build the session backend with cargo run -p booru-cli --features offline -- session"
            .into(),
    )
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let result: Result<(), Box<dyn std::error::Error>> = match args.as_slice() {
        [arg] if arg == "--help" => write!(io::stdout().lock(), "{HELP}").map_err(Into::into),
        [arg] if arg == "--version" => writeln!(
            io::stdout().lock(),
            "booru-cli {}",
            env!("CARGO_PKG_VERSION")
        )
        .map_err(Into::into),
        [arg] if arg == "session" => run_session().await,
        _ => Err("expected --help, --version, or session".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("booru-cli: {error}");
            ExitCode::FAILURE
        }
    }
}
