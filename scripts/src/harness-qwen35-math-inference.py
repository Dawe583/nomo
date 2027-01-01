#!/usr/bin/env python3
"""Offline, single-process MLX inference worker for the NOMO math evaluator."""

import hashlib
import json
import os
import sys
import time
from contextlib import redirect_stdout
from pathlib import Path

os.environ["HF_HUB_OFFLINE"] = "1"
os.environ["TRANSFORMERS_OFFLINE"] = "1"

MODEL_ID = "mlx-community/Qwen3.5-0.8B-8bit"
MODEL_REVISION = "87e768fbfa03994095f3d14527c80c5ae70c5758"
WEIGHTS_SHA256 = "9a887c5731520e33bbd324378ecb7b560c1f750af16a6dc28229d500304e656c"
MAX_TOKENS = 8192
MAX_PROMPT_CHARS = 20_000
RANDOM_SEED = 42


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def main() -> int:
    if len(sys.argv) not in (2, 3):
        print("usage: harness-qwen35-math-inference.py <pinned-model-dir> [adapter-dir]", file=sys.stderr)
        return 2

    model_dir = Path(sys.argv[1]).resolve(strict=True)
    provenance = json.loads((model_dir / "nomo-model-provenance.json").read_text())
    if (provenance.get("model") != MODEL_ID or provenance.get("revision") != MODEL_REVISION or
            provenance.get("weights_sha256") != WEIGHTS_SHA256 or
            sha256_file(model_dir / "model.safetensors") != WEIGHTS_SHA256):
        print("pinned local model integrity check failed", file=sys.stderr)
        return 1

    adapter_dir = None
    if len(sys.argv) == 3:
        runs_dir = (model_dir / "runs").resolve(strict=True)
        adapter_dir = Path(sys.argv[2]).resolve(strict=True)
        if not adapter_dir.is_relative_to(runs_dir) or not (adapter_dir / "adapters.safetensors").is_file():
            print("adapter path is outside the pinned model runs or incomplete", file=sys.stderr)
            return 1

    from mlx_lm import load, stream_generate
    from mlx_lm.sample_utils import make_logits_processors, make_sampler
    import mlx.core as mx

    with redirect_stdout(sys.stderr):
        model, tokenizer = load(str(model_dir), adapter_path=str(adapter_dir) if adapter_dir else None)
    sys.stdout.write(json.dumps({"ready": True}, separators=(",", ":")) + "\n")
    sys.stdout.flush()

    for line in sys.stdin:
        try:
            request = json.loads(line)
            allowed = {"prompt", "thinking", "maxTokens"}
            if (not isinstance(request, dict) or not set(request) <= allowed or
                    "prompt" not in request or
                    not isinstance(request["prompt"], str) or
                    not request["prompt"].strip() or len(request["prompt"]) > MAX_PROMPT_CHARS):
                raise ValueError("invalid inference request")
            thinking = request.get("thinking", True)
            if not isinstance(thinking, bool):
                raise ValueError("invalid inference request")
            max_tokens = request.get("maxTokens", MAX_TOKENS)
            if not isinstance(max_tokens, int) or isinstance(max_tokens, bool) or max_tokens < 1 or max_tokens > MAX_TOKENS:
                raise ValueError("invalid inference request")
            prompt = tokenizer.apply_chat_template(
                [{"role": "user", "content": request["prompt"]}],
                tokenize=False,
                add_generation_prompt=True,
                enable_thinking=thinking,
            )
            started = time.perf_counter()
            chunks = []
            last = None
            mx.random.seed(RANDOM_SEED)
            for response in stream_generate(
                model,
                tokenizer,
                prompt,
                max_tokens=max_tokens,
                sampler=make_sampler(temp=0.6, top_p=0.95, top_k=20),
                logits_processors=make_logits_processors(presence_penalty=1.5),
            ):
                chunks.append(response.text)
                last = response
            if last is None:
                raise RuntimeError("model generated no response")
            output = {
                "text": "".join(chunks),
                "tokens": last.generation_tokens,
                "finishReason": last.finish_reason,
                "latencyMs": round((time.perf_counter() - started) * 1000),
                "generationTokensPerSecond": round(last.generation_tps, 2),
                "promptTokensPerSecond": round(last.prompt_tps, 2),
                "promptTokens": last.prompt_tokens,
                "peakMemoryGB": round(last.peak_memory, 3),
                "sampling": {"thinking": thinking, "temperature": 0.6, "topP": 0.95, "topK": 20, "presencePenalty": 1.5, "seed": RANDOM_SEED},
            }
            mx.clear_cache()
        except Exception:
            output = {"error": "inference_failed"}
        sys.stdout.write(json.dumps(output, ensure_ascii=False, separators=(",", ":")) + "\n")
        sys.stdout.flush()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
