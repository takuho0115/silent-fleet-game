#!/usr/bin/env bash
# Bevy 側を WebAssembly にビルドし、描画方式ごとに web/wasm/<方式>/ へ JS グルーコードと wasm を出力する。
# 方式は webgpu と webgl2 の 2 つ。片方が失敗したら全体を失敗にする。
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WASM_TARGET="wasm32-unknown-unknown"
OUT_NAME="silent_fleet"
TARGET_DIR="${CARGO_TARGET_DIR:-${ROOT_DIR}/target}"
WASM_FILE="${TARGET_DIR}/${WASM_TARGET}/release/${OUT_NAME}.wasm"
BACKENDS=(webgpu webgl2)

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

# ビルドした PC のパスを、パニックの位置や assert の文言に残さない。後ろに書いた規則が優先されるので、広い順に並べる。
SYSROOT="$(rustc --print sysroot)"
CARGO_HOME_DIR="${CARGO_HOME:-${HOME}/.cargo}"
BUILD_RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=${HOME}=/home/build --remap-path-prefix=${CARGO_HOME_DIR}=/cargo --remap-path-prefix=${SYSROOT}=/rustc --remap-path-prefix=${ROOT_DIR}=/src" # RUSTFLAGS に渡す

# wasm-opt は任意。入っていればサイズを詰める。
WASM_OPT_BIN="${WASM_OPT:-}"
if [ -z "${WASM_OPT_BIN}" ]; then
  if command -v wasm-opt >/dev/null 2>&1; then
    WASM_OPT_BIN="wasm-opt"
  elif [ -x "${ROOT_DIR}/node_modules/.bin/wasm-opt" ]; then
    WASM_OPT_BIN="${ROOT_DIR}/node_modules/.bin/wasm-opt"
  fi
fi

# 素材の一覧（名前・SHA-256・バイト数）を作る。
node "${ROOT_DIR}/scripts/build-asset-manifest.mjs"

for backend in "${BACKENDS[@]}"; do
  OUT_DIR="${ROOT_DIR}/web/wasm/${backend}"

  # release で開発用の機能（dev）が有効になっていないことを、機能の一覧で確かめる。
  FEATURES_ENABLED="$(cargo tree --manifest-path "${ROOT_DIR}/Cargo.toml" --target "${WASM_TARGET}" --features "${backend}" --depth 0 -f '{f}')"
  case ",${FEATURES_ENABLED}," in
    *,dev,*) echo "error: release に dev の機能が入っています。" >&2; exit 1 ;;
  esac

  # bin（デスクトップ用）も同名の .wasm を作って衝突するので、ライブラリだけをビルドする。
  RUSTFLAGS="${BUILD_RUSTFLAGS}" \
    cargo build --manifest-path "${ROOT_DIR}/Cargo.toml" --release --lib --target "${WASM_TARGET}" --features "${backend}"

  rm -rf "${OUT_DIR}"
  mkdir -p "${OUT_DIR}"
  wasm-bindgen --target web --out-dir "${OUT_DIR}" --out-name "${OUT_NAME}" "${WASM_FILE}"

  BG_WASM="${OUT_DIR}/${OUT_NAME}_bg.wasm"
  echo "[${backend}] size before wasm-opt: $(wc -c < "${BG_WASM}") bytes"
  if [ -n "${WASM_OPT_BIN}" ]; then
    # DWARF（.debug_*）と name の節を除く。有効にする機能は wasm の target_features セクションから読ませる。
    "${WASM_OPT_BIN}" -Oz --strip-debug --strip-producers "${BG_WASM}" -o "${BG_WASM}.opt"
    mv "${BG_WASM}.opt" "${BG_WASM}"
    echo "[${backend}] size after wasm-opt:  $(wc -c < "${BG_WASM}") bytes"
  else
    echo "note: wasm-opt が無いので最適化を省略しました（任意）。npm i -g binaryen か WASM_OPT=<パス> で使えます。"
  fi
  echo "done: ${OUT_DIR}/${OUT_NAME}.js"
done
