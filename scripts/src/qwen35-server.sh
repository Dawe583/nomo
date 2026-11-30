#!/bin/sh
set -eu

app_support="$HOME/Library/Application Support/NOMO"
model="$app_support/models/Qwen3.5-0.8B-8bit"
cli="$app_support/venvs/qwen35-mlx-vlm/bin/mlx_lm.server"
python="$app_support/venvs/qwen35-mlx-vlm/bin/python"
port="${NOMO_QWEN35_PORT:-8080}"
max_tokens="${NOMO_QWEN35_MAX_TOKENS:-512}"

if [ "$#" -ne 0 ]; then
  printf '%s\n' 'Usage: qwen35-server (configure NOMO_QWEN35_PORT and NOMO_QWEN35_ADAPTER in the environment)' >&2
  exit 2
fi

case "$port" in
  ''|*[!0-9]*) printf '%s\n' 'NOMO_QWEN35_PORT must be an integer from 1024 to 65535.' >&2; exit 2 ;;
esac
if [ "${#port}" -gt 5 ] || [ "$port" -lt 1024 ] || [ "$port" -gt 65535 ]; then
  printf '%s\n' 'NOMO_QWEN35_PORT must be an integer from 1024 to 65535.' >&2
  exit 2
fi

case "$max_tokens" in
  ''|*[!0-9]*) printf '%s\n' 'NOMO_QWEN35_MAX_TOKENS must be an integer from 1 to 2048.' >&2; exit 2 ;;
esac
if [ "${#max_tokens}" -gt 4 ] || [ "$max_tokens" -lt 1 ] || [ "$max_tokens" -gt 2048 ]; then
  printf '%s\n' 'NOMO_QWEN35_MAX_TOKENS must be an integer from 1 to 2048.' >&2
  exit 2
fi

if [ ! -x "$cli" ] || [ ! -x "$python" ] || [ ! -f "$model/model.safetensors" ] || [ ! -f "$model/config.json" ]; then
  printf '%s\n' "Qwen3.5 MLX model or runtime is missing under: $app_support" >&2
  exit 127
fi

set -- --model "$model"
adapter_name="${NOMO_QWEN35_ADAPTER:-}"
if [ -n "$adapter_name" ]; then
  case "$adapter_name" in
    *[!A-Za-z0-9_-]*) printf '%s\n' 'NOMO_QWEN35_ADAPTER must be one local run directory name.' >&2; exit 2 ;;
  esac

  runs="$model/runs"
  adapter="$runs/$adapter_name"
  adapter="$("$python" - "$runs" "$adapter" <<'PY'
import sys
from pathlib import Path

try:
    root = Path(sys.argv[1]).resolve(strict=True)
    target = Path(sys.argv[2]).resolve(strict=True)
except OSError as error:
    raise SystemExit(f"Adapter run is unavailable: {error}")

if target == root or root not in target.parents:
    raise SystemExit("Adapter must resolve inside the pinned model runs directory.")
if not target.is_dir() or not (target / "adapter_config.json").is_file() or not (target / "adapters.safetensors").is_file():
    raise SystemExit("Adapter run must contain adapter_config.json and adapters.safetensors.")
print(target)
PY
)"
  set -- "$@" --adapter-path "$adapter"
fi

export HF_HUB_OFFLINE=1
export TRANSFORMERS_OFFLINE=1
exec "$cli" "$@" \
  --host 127.0.0.1 \
  --port "$port" \
  --allowed-origins '' \
  --temp 0 \
  --max-tokens "$max_tokens" \
  --chat-template-args '{"enable_thinking":false}' \
  --log-level WARNING
