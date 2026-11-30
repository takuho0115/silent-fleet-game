//! wasm-bindgen の export と、JS のコールバック呼び出し。

use wasm_bindgen::prelude::*;

use super::commands::push_command;

#[wasm_bindgen]
extern "C" {
    // window.__sfBridge が無いと JS 側で TypeError になる。`catch` で受けて握りつぶす。
    #[wasm_bindgen(js_namespace = ["window", "__sfBridge"], js_name = onEvent, catch)]
    fn on_event(json: &str) -> Result<(), JsValue>;
}

pub fn call_on_event(json: &str) {
    // 通知先が無いだけなので、失敗は無視してよい。
    let _ = on_event(json);
}

/// Bevy の App を起動する。`init()` の後に 1 回だけ呼ぶ。
#[wasm_bindgen]
pub fn start() {
    crate::run();
}

/// 発令所コマンドをキューに積む。種類と値は docs/bridge-protocol.md を参照。
#[wasm_bindgen]
pub fn send_command(kind: &str, value: f64) {
    push_command(kind, value);
}
