//! C-15 通知の送出。`NotificationReady` を JSON にして受け口へ渡す。受け口の実体（wasm の `onEvent`）は `wasm.rs`。
//!
//! 出典: `docs/detailed-design/bridge.md` 3.1、4.5。シリアライズの失敗と、受け口が無い・例外を投げた場合は、
//! その通知を捨てて続ける（SE-10、SE-11）。`unwrap` と `expect` を使わない（RL-09）。

use crate::bridge::events::{EncodeFault, Notification};
use crate::units::{Count, Delivery, WireJson};

/// 受け口が通知を受け取れなかったことを表す失敗（SE-10）。理由の文字列は外へ出さない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SinkFault;

/// 通知の受け口。
pub trait NotificationSink {
    fn deliver(&mut self, json: &WireJson) -> Result<(), SinkFault>;
}

/// 渡せた件数と、捨てた件数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeliveryTally {
    pub delivered: Count,
    pub dropped: Count,
}

impl DeliveryTally {
    fn none() -> DeliveryTally {
        DeliveryTally {
            delivered: Count::of_len(0),
            dropped: Count::of_len(0),
        }
    }
}

/// 通知を出した順に 1 件ずつ渡す。`encode` は JSON にする関数で、既定は `Notification::to_json`。
pub fn deliver_with(
    notifications: &[Notification],
    encode: &mut dyn FnMut(&Notification) -> Result<WireJson, EncodeFault>,
    sink: &mut dyn NotificationSink,
) -> DeliveryTally {
    let mut tally: DeliveryTally = DeliveryTally::none();
    for notification in notifications {
        let outcome: Delivery = match encode(notification) {
            Ok(json) => {
                if sink.deliver(&json).is_ok() {
                    Delivery::Delivered
                } else {
                    Delivery::Dropped
                }
            }
            Err(_) => Delivery::Dropped,
        };
        match outcome {
            Delivery::Delivered => tally.delivered = tally.delivered.increment(),
            Delivery::Dropped => tally.dropped = tally.dropped.increment(),
        }
    }
    tally
}

pub fn deliver_all(
    notifications: &[Notification],
    sink: &mut dyn NotificationSink,
) -> DeliveryTally {
    deliver_with(
        notifications,
        &mut |notification: &Notification| notification.to_json(),
        sink,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::events::PingPhase;
    use crate::units::InjectedFault;

    struct Recording {
        seen: Vec<WireJson>,
        fail_first: InjectedFault,
    }

    impl NotificationSink for Recording {
        fn deliver(&mut self, json: &WireJson) -> Result<(), SinkFault> {
            if self.fail_first == InjectedFault::Armed {
                self.fail_first = InjectedFault::Off;
                return Err(SinkFault);
            }
            self.seen.push(json.clone());
            Ok(())
        }
    }

    #[test]
    fn a_failing_sink_drops_only_that_notification() {
        let mut sink: Recording = Recording {
            seen: Vec::new(),
            fail_first: InjectedFault::Armed,
        };
        let batch: Vec<Notification> = vec![
            Notification::Ping(PingPhase::Sent),
            Notification::Ping(PingPhase::Echo),
        ];
        let tally: DeliveryTally = deliver_all(&batch, &mut sink);
        assert_eq!(
            tally,
            DeliveryTally {
                delivered: Count::of_len(1),
                dropped: Count::of_len(1)
            }
        );
        assert_eq!(sink.seen.len(), 1);
    }
}
