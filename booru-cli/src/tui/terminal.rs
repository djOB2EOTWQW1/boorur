use std::io::{self, IsTerminal, Write};

use crossterm::{
    cursor::{Hide, MoveTo, Show},
    execute, queue,
    style::Print,
    terminal::{
        self, Clear, ClearType, DisableLineWrap, EnableLineWrap, EnterAlternateScreen,
        LeaveAlternateScreen,
    },
};

use super::text;

pub struct Terminal {
    output: io::Stdout,
}

impl Terminal {
    pub fn enter() -> io::Result<Self> {
        if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            return Err(io::Error::other(text::TTY_REQUIRED));
        }
        terminal::enable_raw_mode()?;
        let mut term = Self {
            output: io::stdout(),
        };
        execute!(term.output, EnterAlternateScreen, Hide, DisableLineWrap)?;
        Ok(term)
    }

    pub fn draw(&mut self, rows: Vec<String>, size: (u16, u16)) -> io::Result<()> {
        let mut out = self.output.lock();
        queue!(out, MoveTo(0, 0), Clear(ClearType::All))?;
        for (row, line) in rows.iter().take(usize::from(size.1)).enumerate() {
            // Provider data, filenames and error details are text, never terminal commands.
            let line: String = line
                .chars()
                .map(|ch| if ch.is_control() { '�' } else { ch })
                .take(usize::from(size.0))
                .collect();
            queue!(out, MoveTo(0, row as u16), Print(line))?;
        }
        out.flush()
    }
}

/// Keep blocking keyboard reads off the application runtime. Closing the receiver
/// also releases the reader when the terminal is idle.
pub fn events() -> tokio::sync::mpsc::Receiver<io::Result<crossterm::event::Event>> {
    use crossterm::event;
    let (tx, rx) = tokio::sync::mpsc::channel(16);
    tokio::task::spawn_blocking(move || {
        while !tx.is_closed() {
            let item = match event::poll(std::time::Duration::from_millis(100)) {
                Ok(false) => continue,
                Ok(true) => event::read(),
                Err(error) => Err(error),
            };
            let failed = item.is_err();
            if tx.blocking_send(item).is_err() || failed {
                break;
            }
        }
    });
    rx
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = execute!(self.output, EnableLineWrap, Show, LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
    }
}
