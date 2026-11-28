//! Terminal output helpers.

use std::io::IsTerminal;

use serde_json::Value;

const RESET: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[2m";
const RED: &str = "\x1b[31m";
const GREEN: &str = "\x1b[32m";
const YELLOW: &str = "\x1b[33m";
const BLUE: &str = "\x1b[34m";
const CYAN: &str = "\x1b[36m";

/// Output sink with optional JSON and color modes.
#[derive(Debug, Clone)]
pub struct Output {
    /// Emit raw JSON.
    pub json: bool,
    /// ANSI colors enabled.
    pub color: bool,
}

impl Output {
    /// Build an output sink from global CLI flags.
    pub fn new(json: bool, no_color: bool) -> Output {
        let color = !no_color && std::io::stdout().is_terminal();
        Output { json, color }
    }

    fn paint(&self, color: &str, text: &str) -> String {
        if self.color {
            format!("{color}{text}{RESET}")
        } else {
            text.to_string()
        }
    }

    /// Bold text.
    pub fn bold(&self, text: &str) -> String {
        self.paint(BOLD, text)
    }

    /// Dim text.
    pub fn dim(&self, text: &str) -> String {
        self.paint(DIM, text)
    }

    /// Green text.
    pub fn green(&self, text: &str) -> String {
        self.paint(GREEN, text)
    }

    /// Yellow text.
    pub fn yellow(&self, text: &str) -> String {
        self.paint(YELLOW, text)
    }

    /// Red text.
    pub fn red(&self, text: &str) -> String {
        self.paint(RED, text)
    }

    /// Cyan text.
    pub fn cyan(&self, text: &str) -> String {
        self.paint(CYAN, text)
    }

    /// Blue text.
    pub fn blue(&self, text: &str) -> String {
        self.paint(BLUE, text)
    }

    /// Print a pretty JSON document.
    pub fn print_json(&self, value: &Value) {
        match serde_json::to_string_pretty(value) {
            Ok(text) => println!("{text}"),
            Err(error) => eprintln!("无法序列化 JSON: {error}"),
        }
    }

    /// Print a line.
    pub fn line(&self, text: impl AsRef<str>) {
        println!("{}", text.as_ref());
    }

    /// Print a blank line.
    pub fn blank(&self) {
        println!();
    }

    /// Print a section heading.
    pub fn heading(&self, text: &str) {
        println!("{}", self.bold(text));
    }

    /// Print `label: value`.
    pub fn kv(&self, label: &str, value: impl AsRef<str>) {
        println!("  {} {}", self.dim(&format!("{label:<14}")), value.as_ref());
    }

    /// Print a success message.
    pub fn success(&self, message: &str) {
        println!("{} {}", self.green("✓"), message);
    }

    /// Print a warning.
    pub fn warn(&self, message: &str) {
        println!("{} {}", self.yellow("!"), message);
    }

    /// Print an error to stderr.
    pub fn error(&self, message: &str) {
        eprintln!("{} {}", self.red("✗"), message);
    }

    /// Print a labelled status line.
    pub fn check(&self, ok: bool, label: &str, detail: &str) {
        let mark = if ok {
            self.green("✓")
        } else {
            self.yellow("!")
        };
        println!("  {mark} {label:<22} {detail}");
    }
}

/// Format an epoch-millisecond timestamp in the local timezone.
pub fn format_timestamp(epoch_ms: u64) -> String {
    if epoch_ms == 0 {
        return "从未".to_string();
    }
    let seconds = (epoch_ms / 1000) as libc::time_t;
    // SAFETY: localtime_r only writes into the provided struct.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let result = unsafe { libc::localtime_r(&seconds, &mut tm) };
    if result.is_null() {
        return format!("{epoch_ms} ms");
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps() {
        assert_eq!(format_timestamp(0), "从未");
        // The exact output depends on the local timezone; only the shape is checked.
        let formatted = format_timestamp(1_700_000_000_000);
        assert_eq!(formatted.len(), 19, "{formatted}");
        assert!(formatted.starts_with("2023-11-1"), "{formatted}");
    }
}
