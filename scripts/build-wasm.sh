#!/usr/bin/env bash
# Bevy 側を WebAssembly にビルドし、web/pkg/ に JS グルーコードを出力する。
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WASM_TARGET="wasm32-unknown-unknown"
OUT_DIR="${ROOT_DIR}/web/pkg"
OUT_NAME="silent_fleet"
WASM_FILE="${ROOT_DIR}/target/${WASM_TARGET}/release/${OUT_NAME}.wasm"

if ! rustup target list --installed | grep -qx "${WASM_TARGET}"; then
  echo "error: ターゲット ${WASM_TARGET} が入っていません。" >&2
  echo "  rustup target add ${WASM_TARGET}" >&2
  exit 1
fi

# wasm-bindgen-cli は、Cargo.lock の wasm-bindgen と同じバージョンでないと動かない。
LOCKED_VERSION="$(grep -A1 '^name = "wasm-bindgen"$' "${ROOT_DIR}/Cargo.lock" | sed -n 's/^version = "\(.*\)"/\1/p')"
if [ -z "${LOCKED_VERSION}" ]; then
  echo "error: Cargo.lock から wasm-bindgen のバージョンを読めません。先に cargo fetch を実行してください。" >&2
  exit 1
fi
if ! command -v wasm-bindgen >/dev/null 2>&1; then
  echo "error: wasm-bindgen-cli が入っていません。" >&2
  echo "  cargo install wasm-bindgen-cli --version ${LOCKED_VERSION} --locked" >&2
  exit 1
fi
INSTALLED_VERSION="$(wasm-bindgen --version | awk '{print $2}')"
if [ "${INSTALLED_VERSION}" != "${LOCKED_VERSION}" ]; then
  echo "error: wasm-bindgen-cli ${INSTALLED_VERSION} は Cargo.lock の ${LOCKED_VERSION} と合いません。" >&2
  echo "  cargo install wasm-bindgen-cli --version ${LOCKED_VERSION} --locked --force" >&2
  exit 1
fi

# bin（デスクトップ用）も同名の .wasm を作って衝突するので、ライブラリだけをビルドする。
cargo build --manifest-path "${ROOT_DIR}/Cargo.toml" --release --lib --target "${WASM_TARGET}"

mkdir -p "${OUT_DIR}"
wasm-bindgen --target web --out-dir "${OUT_DIR}" --out-name "${OUT_NAME}" "${WASM_FILE}"

# wasm-opt は任意。入っていればサイズを詰める。
WASM_OPT_BIN="${WASM_OPT:-}"
if [ -z "${WASM_OPT_BIN}" ]; then
  if command -v wasm-opt >/dev/null 2>&1; then
    WASM_OPT_BIN="wasm-opt"
  elif [ -x "${ROOT_DIR}/node_modules/.bin/wasm-opt" ]; then
    WASM_OPT_BIN="${ROOT_DIR}/node_modules/.bin/wasm-opt"
  fi
fi
BG_WASM="${OUT_DIR}/${OUT_NAME}_bg.wasm"
echo "size before wasm-opt: $(wc -c < "${BG_WASM}") bytes"
if [ -n "${WASM_OPT_BIN}" ]; then
  # 有効にする機能は wasm の target_features セクションから読ませる。--all-features はブラウザが未対応の機能まで使う。
  "${WASM_OPT_BIN}" -Oz "${BG_WASM}" -o "${BG_WASM}.opt"
  mv "${BG_WASM}.opt" "${BG_WASM}"
  echo "size after wasm-opt:  $(wc -c < "${BG_WASM}") bytes"
else
  echo "note: wasm-opt が無いので最適化を省略しました（任意）。npm i -g binaryen か WASM_OPT=<パス> で使えます。"
fi

echo "done: ${OUT_DIR}/${OUT_NAME}.js"
