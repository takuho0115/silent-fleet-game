//! クルーの無線ログの文面。Bevy に依存しない。

use crate::bridge::commands::{Command, CommandError};
use crate::bridge::events::{BridgeEvent, CrewRole};
use crate::submarine::arrival::Arrival;
use crate::submarine::control::{heading_error_deg, SILENT_SPEED_LIMIT_KT};
use crate::units::{Degrees, Meters};

fn helm(text: String) -> BridgeEvent {
    BridgeEvent::crew(CrewRole::Helm, text)
}

/// コマンド受領時の復唱。`current_*` は受領時点の針路と深度。
pub fn acknowledge(command: Command, current_heading: Degrees, current_depth: Meters) -> BridgeEvent {
    match command {
        Command::Heading(target) => {
            let call: &str = if heading_error_deg(target, current_heading) >= 0.0 { "面舵" } else { "取舵" };
            helm(format!("{call}、針路 {target:.0} ヨーソロー"))
        }
        Command::Depth(target) => {
            if (target - current_depth).abs() < f32::EPSILON {
                helm(format!("深度 {target:.0} を維持します"))
            } else if target > current_depth {
                helm(format!("深度 {target:.0} まで潜航します"))
            } else {
                helm(format!("深度 {target:.0} まで浮上します"))
            }
        }
        Command::Speed(target) => helm(format!("速力 {target:.0} ノット、ヨーソロー")),
        Command::Silent(true) => BridgeEvent::crew(CrewRole::Xo, "静粛航行に移行します"),
        Command::Silent(false) => BridgeEvent::crew(CrewRole::Xo, "静粛航行を解除します"),
        Command::Ping => BridgeEvent::crew(CrewRole::Sonar, "ピン打ちます"),
    }
}

/// 静粛航行の上限で速力を抑えたときの報告。
pub fn speed_capped() -> BridgeEvent {
    BridgeEvent::crew(
        CrewRole::Xo,
        format!("静粛航行中のため、速力は {SILENT_SPEED_LIMIT_KT:.0} ノットに制限します"),
    )
}

pub fn reject(error: CommandError) -> BridgeEvent {
    let text: &str = match error {
        CommandError::UnknownKind => "復唱できません。命令の種類が分かりません",
        CommandError::NotFinite => "復唱できません。数値が正しくありません",
    };
    helm(text.to_owned())
}

pub fn arrived(arrival: Arrival) -> BridgeEvent {
    match arrival {
        Arrival::Heading(target) => helm(format!("針路 {target:.0} に達しました")),
        Arrival::Depth(target) => helm(format!("深度 {target:.0} に達しました")),
        Arrival::Speed(target) => helm(format!("速力 {target:.0} ノットに達しました")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(event: BridgeEvent) -> (CrewRole, String) {
        match event {
            BridgeEvent::Crew { role, text } => (role, text),
            other => panic!("expected crew event, got {other:?}"),
        }
    }

    #[test]
    fn right_turn_is_omokaji_and_left_is_torikaji() {
        assert_eq!(text(acknowledge(Command::Heading(130.0), 100.0, 0.0)).1, "面舵、針路 130 ヨーソロー");
        assert_eq!(text(acknowledge(Command::Heading(50.0), 100.0, 0.0)).1, "取舵、針路 50 ヨーソロー");
    }

    #[test]
    fn turn_direction_uses_the_short_way_across_north() {
        assert!(text(acknowledge(Command::Heading(10.0), 350.0, 0.0)).1.starts_with("面舵"));
    }

    #[test]
    fn depth_calls_distinguish_dive_and_rise() {
        assert!(text(acknowledge(Command::Depth(200.0), 100.0, 100.0)).1.contains("潜航"));
        assert!(text(acknowledge(Command::Depth(50.0), 100.0, 100.0)).1.contains("浮上"));
    }

    #[test]
    fn silent_and_ping_come_from_the_right_station() {
        assert_eq!(text(acknowledge(Command::Silent(true), 0.0, 0.0)), (CrewRole::Xo, "静粛航行に移行します".to_owned()));
        assert_eq!(text(acknowledge(Command::Ping, 0.0, 0.0)), (CrewRole::Sonar, "ピン打ちます".to_owned()));
    }

    #[test]
    fn arrival_lines_name_the_target() {
        assert_eq!(text(arrived(Arrival::Depth(100.0))).1, "深度 100 に達しました");
        assert_eq!(text(arrived(Arrival::Heading(130.0))).1, "針路 130 に達しました");
    }

    #[test]
    fn rejection_says_it_cannot_repeat_the_order() {
        assert!(text(reject(CommandError::UnknownKind)).1.starts_with("復唱できません"));
    }
}
