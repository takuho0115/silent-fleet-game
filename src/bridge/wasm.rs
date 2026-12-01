//! C-15 wasm 境界。wasm-bindgen の export と、JS の `onEvent` の呼び出し。判定は置かない。
//!
//! 出典: `docs/detailed-design/bridge.md` 2.1、4.5。wasm32 のときだけ入る。WebGPU / WebGL2 の feature には依存しない
//! （切り替えは core-assembly の `Cargo.toml`）。開発用の下令は足さない（RL-11）。

use wasm_bindgen::prelude::*;

use super::commands::push_command;
use super::deliver::{NotificationSink, SinkFault};
use crate::units::WireJson;

#[wasm_bindgen]
extern "C" {
    // window.__sfBridge が無い・例外を投げたときは `catch` で受けて、その通知だけを捨てる（SE-10）。
    #[wasm_bindgen(js_namespace = ["window", "__sfBridge"], js_name = onEvent, catch)]
    fn on_event(json: &str) -> Result<(), JsValue>; // primitive-ok: 外部の API の型（wasm-bindgen の onEvent の引数）
}

/// JS の `window.__sfBridge.onEvent` へ渡す受け口。
pub struct JsSink;

impl NotificationSink for JsSink {
    fn deliver(&mut self, json: &WireJson) -> Result<(), SinkFault> {
        on_event(json.as_str()).map_err(|_| SinkFault)
    }
}

/// Bevy の App を起動する。`window.__sfBridge.onEvent` を定義したあとで、1 回だけ呼ぶ。
/// 起動に失敗したときは JS の例外にする（C-31 が SE-02 の動作にする）。種別の名前だけを載せ、環境の情報は載せない。
#[wasm_bindgen]
pub fn start() -> Result<(), JsError> {
    crate::run().map_err(|error| JsError::new(&format!("{error:?}")))
}

/// 下令の JSON 文字列 1 つをキューに積む。判定は C-12 が行う。
#[wasm_bindgen]
// primitive-ok: 外部の API の型（wasm-bindgen が JS から受ける send_command の引数。検査は C-12 が行う）
pub fn send_command(json: &str) {
    // primitive-ok: 外部の API の型（wasm-bindgen の export の引数）
    push_command(&WireJson::new(json.to_owned()));
}
