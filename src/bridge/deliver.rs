//! C-15 通知の送出。`NotificationReady` を JSON にして受け口へ渡す。受け口の実体（wasm の `onEvent`）は `wasm.rs`。
//!
//! 出典: `docs/detailed-design/bridge.md` 3.1、4.5。シリアライズの失敗と、受け口が無い・例外を投げた場合は、
//! その通知を捨てて続ける（SE-10、SE-11）。`unwrap` と `expect` を使わない（RL-09）。

use crate::bridge::events::{EncodeFault, Notification};

/// 受け口が通知を受け取れなかったことを表す失敗（SE-10）。理由の文字列は外へ出さない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SinkFault;

/// 通知の受け口。
pub trait NotificationSink {
    fn deliver(&mut self, json: &str) -> Result<(), SinkFault>; // primitive-ok: ブラウザ側へ渡す JSON
}

/// 渡せた件数と、捨てた件数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DeliveryTally {
    pub delivered: usize, // primitive-ok: 件数
    pub dropped: usize,   // primitive-ok: 件数
}

/// 通知を出した順に 1 件ずつ渡す。`encode` は JSON にする関数で、既定は `Notification::to_json`。
pub fn deliver_with(
    notifications: &[Notification],
    encode: &mut dyn FnMut(&Notification) -> Result<String, EncodeFault>, // primitive-ok: ブラウザ側へ渡す JSON
    sink: &mut dyn NotificationSink,
) -> DeliveryTally {
    let mut tally: DeliveryTally = DeliveryTally::default();
    for notification in notifications {
        let delivered: bool = match encode(notification) { // primitive-ok: 真偽の判定結果
            Ok(json) => sink.deliver(&json).is_ok(),
            Err(_) => false,
        };
        if delivered {
            tally.delivered += 1;
        } else {
            tally.dropped += 1;
        }
    }
    tally
}

pub fn deliver_all(notifications: &[Notification], sink: &mut dyn NotificationSink) -> DeliveryTally {
    deliver_with(notifications, &mut |notification: &Notification| notification.to_json(), sink)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::events::PingPhase;

    struct Recording {
        seen: Vec<String>, // primitive-ok: 試験用の値
        fail_first: bool,  // primitive-ok: 試験用の値
    }

    impl NotificationSink for Recording {
        fn deliver(&mut self, json: &str) -> Result<(), SinkFault> { // primitive-ok: 試験用の値
            if std::mem::take(&mut self.fail_first) {
                return Err(SinkFault);
            }
            self.seen.push(json.to_owned());
            Ok(())
        }
    }

    #[test]
    fn a_failing_sink_drops_only_that_notification() {
        let mut sink: Recording = Recording { seen: Vec::new(), fail_first: true };
        let batch: Vec<Notification> = vec![Notification::Ping(PingPhase::Sent), Notification::Ping(PingPhase::Echo)];
        let tally: DeliveryTally = deliver_all(&batch, &mut sink);
        assert_eq!(tally, DeliveryTally { delivered: 1, dropped: 1 });
        assert_eq!(sink.seen.len(), 1);
    }
}
