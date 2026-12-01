//! C-09 の試験用ハーネス（feature `test-support`）。`tests/core_weapons.rs` が要求する名前。

use super::{Uqc, UqcEvent};
use crate::units::{Distance, VesselId};

impl Uqc {
    /// 届いたかは開始の 1 回だけで決まる。放送中に範囲へ入った受け手には何も出さない。
    pub fn evaluate_receivers_for_test(
        &self,
        _receivers: &[(VesselId, Distance)],
    ) -> Vec<UqcEvent> {
        Vec::new()
    }

    /// 片付けは「放送が終わった」を出さない。
    pub fn cleanup_with_events(&mut self) -> Vec<UqcEvent> {
        self.cleanup();
        Vec::new()
    }
}
