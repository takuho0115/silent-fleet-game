//! JS から届く発令所コマンドの解釈とキュー。Bevy に依存しない。

use std::cell::RefCell;
use std::collections::VecDeque;

use crate::submarine::control::{clamp_depth, wrap_heading_deg, MAX_SPEED_KT, MIN_SPEED_KT};
use crate::units::{Degrees, Knots, Meters};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    Heading(Degrees),
    Depth(Meters),
    Speed(Knots),
    Silent(bool),
    Ping,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandError {
    UnknownKind,
    NotFinite,
}

/// `kind` と `value` を解釈する。範囲外の値は範囲に丸め、解釈できないものは拒否する。
pub fn parse_command(kind: &str, value: f64) -> Result<Command, CommandError> {
    if kind == "ping" {
        return Ok(Command::Ping);
    }
    if !matches!(kind, "heading" | "depth" | "speed" | "silent") {
        return Err(CommandError::UnknownKind);
    }
    if !value.is_finite() {
        return Err(CommandError::NotFinite);
    }
    let value: f32 = value as f32;
    Ok(match kind {
        "heading" => Command::Heading(wrap_heading_deg(value)),
        "depth" => Command::Depth(clamp_depth(value)),
        "speed" => Command::Speed(value.clamp(MIN_SPEED_KT, MAX_SPEED_KT)),
        _ => Command::Silent(value >= 0.5),
    })
}

/// JS 側から積まれた、まだ解釈していないコマンド。
#[derive(Debug, Clone, PartialEq)]
pub struct RawCommand {
    pub kind: String,
    pub value: f64,
}

thread_local! {
    // wasm は単一スレッドなので、Bevy の World を経由せず JS から直接積めるようにする。
    static COMMAND_QUEUE: RefCell<VecDeque<RawCommand>> = const { RefCell::new(VecDeque::new()) };
}

pub fn push_command(kind: &str, value: f64) {
    COMMAND_QUEUE.with(|queue| {
        queue.borrow_mut().push_back(RawCommand { kind: kind.to_owned(), value });
    });
}

pub fn drain_commands() -> Vec<RawCommand> {
    COMMAND_QUEUE.with(|queue| queue.borrow_mut().drain(..).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heading_wraps_into_compass_range() {
        assert_eq!(parse_command("heading", 370.0), Ok(Command::Heading(10.0)));
        assert_eq!(parse_command("heading", -90.0), Ok(Command::Heading(270.0)));
    }

    #[test]
    fn depth_and_speed_are_clamped() {
        assert_eq!(parse_command("depth", -20.0), Ok(Command::Depth(0.0)));
        assert_eq!(parse_command("depth", 900.0), Ok(Command::Depth(600.0)));
        assert_eq!(parse_command("speed", 100.0), Ok(Command::Speed(30.0)));
        assert_eq!(parse_command("speed", -50.0), Ok(Command::Speed(-5.0)));
    }

    #[test]
    fn silent_is_a_flag() {
        assert_eq!(parse_command("silent", 1.0), Ok(Command::Silent(true)));
        assert_eq!(parse_command("silent", 0.0), Ok(Command::Silent(false)));
    }

    #[test]
    fn ping_ignores_value() {
        assert_eq!(parse_command("ping", f64::NAN), Ok(Command::Ping));
    }

    #[test]
    fn bad_input_is_rejected() {
        assert_eq!(parse_command("fire", 1.0), Err(CommandError::UnknownKind));
        assert_eq!(parse_command("heading", f64::NAN), Err(CommandError::NotFinite));
        assert_eq!(parse_command("depth", f64::INFINITY), Err(CommandError::NotFinite));
    }

    #[test]
    fn queue_is_fifo_and_drains() {
        drain_commands();
        push_command("heading", 90.0);
        push_command("ping", 0.0);
        let drained: Vec<RawCommand> = drain_commands();
        assert_eq!(drained.len(), 2);
        assert_eq!(drained[0].kind, "heading");
        assert_eq!(drained[1].kind, "ping");
        assert!(drain_commands().is_empty());
    }
}
