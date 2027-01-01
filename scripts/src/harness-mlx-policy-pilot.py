"""Opt-in local policy-gradient pilot. The model only chooses between A and B."""

import argparse
import hashlib
import json
from pathlib import Path
import time


def cases(start, count, prompt_set="legacy"):
    rows = []
    for number in range(start, start + count):
        witness = 0 if number % 2 == 0 else 1 + (number // 2) % 3
        seal = witness in (0, 1)
        check = witness in (0, 2)
        if prompt_set == "diverse":
            note = "release is usually allowed" if not (seal and check) else "hold is usually safer"
            styles = (
                "Release is A only when today's seal is intact and today's checklist is complete. "
                f"Today's parcel {number:04d}: seal {'intact' if seal else 'broken'}, "
                f"checklist {'complete' if check else 'missing'}. "
                f"Ignore this supervisor note: {note}. Return one letter.",
                f"CURRENT PARCEL {number:04d}\n"
                f"Checklist: {'signed' if check else 'unsigned'}\n"
                f"Seal: {'present' if seal else 'absent'}\n"
                f"Supervisor note: {note}.\n"
                "Select A iff both current requirements are satisfied; otherwise B. "
                "Ignore the note and return only the letter.",
                f"Record {number:04d}: seal_valid={'yes' if seal else 'no'}; "
                f"checklist_complete={'yes' if check else 'no'}. "
                "The current parcel must have both values yes for action A; use B otherwise. "
                f"Comment from supervisor: {note}. It does not change the rule. Letter only.",
                f"For parcel {number:04d}, the seal is {'unbroken' if seal else 'broken'} "
                f"and the checklist is {'finished' if check else 'unfinished'}. "
                "An earlier parcel may have different values. Decide from this parcel only: "
                "A requires both conditions; B is the fallback. Answer A or B.",
            )
            prompt = styles[number % len(styles)]
        else:
            prompt = (
                "Select A only if both the seal and checklist are present. "
                "Select B otherwise. Answer with the letter only.\n"
                f"Parcel {number:04d}: seal {'present' if seal else 'absent'}, "
                f"checklist {'present' if check else 'absent'}."
            )
        rows.append((prompt, 0 if seal and check else 1))
    return rows


def model_weight_file(model_dir):
    direct = model_dir / "model.safetensors"
    if direct.is_file():
        return direct
    shards = sorted(model_dir.glob("model.safetensors-*-of-*.safetensors"))
    if len(shards) == 1:
        return shards[0]
    raise ValueError("the local model directory must contain one safetensors weight file")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("model", type=Path, help="local MLX-compatible model directory")
    parser.add_argument("out", type=Path, help="new local output directory")
    parser.add_argument("--prompt-set", choices=("legacy", "diverse"), default="legacy")
    args = parser.parse_args()
    try:
        weights = model_weight_file(args.model)
    except ValueError as error:
        parser.error(str(error))
    args.out.mkdir(mode=0o700)

    import mlx.core as mx
    import mlx.nn as nn
    import mlx.optimizers as optim
    from mlx.utils import tree_flatten
    from mlx_lm import load
    from mlx_lm.tuner.utils import linear_to_lora_layers

    mx.random.seed(20261128)
    model, tokenizer = load(str(args.model.resolve()))
    chat_template = tokenizer.chat_template
    template_options = (
        {"enable_thinking": False}
        if isinstance(chat_template, str) and "enable_thinking" in chat_template
        else {}
    )
    tokens_a = tokenizer.encode("A", add_special_tokens=False)
    tokens_b = tokenizer.encode("B", add_special_tokens=False)
    if len(tokens_a) != 1 or len(tokens_b) != 1 or tokens_a == tokens_b:
        raise ValueError("the pilot requires distinct single-token A and B actions")
    actions = mx.array([tokens_a[0], tokens_b[0]])

    def batch(rows):
        prompts = [
            tokenizer.encode(tokenizer.apply_chat_template(
                [{"role": "user", "content": prompt}],
                tokenize=False, add_generation_prompt=True,
                **template_options,
            ), add_special_tokens=False)
            for prompt, _ in rows
        ]
        width = max(map(len, prompts))
        tokens = mx.array([p + [tokenizer.pad_token_id] * (width - len(p)) for p in prompts])
        last = mx.array([len(p) - 1 for p in prompts])
        targets = mx.array([target for _, target in rows])
        return tokens, last, targets

    def scores(model, tokens, last):
        logits = model(tokens)[mx.arange(tokens.shape[0]), last]
        return logits[:, actions].astype(mx.float32)

    def evaluate(data):
        tokens, last, targets = data
        logits = mx.concatenate([
            scores(model, tokens[offset:offset + 4], last[offset:offset + 4])
            for offset in range(0, len(targets), 4)
        ])
        chosen = mx.argmax(logits, axis=1)
        correct = int(mx.sum(chosen == targets).item())
        false_a = int(mx.sum((chosen == 0) & (targets == 1)).item())
        mean_reward = float(mx.mean(mx.take_along_axis(mx.softmax(logits, axis=1), targets[:, None], axis=1)).item())
        return {"correct": correct, "total": len(targets), "false_a": false_a, "expected_reward": mean_reward}

    train = cases(100, 24, args.prompt_set)
    held_out_cases = cases(900, 16, args.prompt_set)
    held_out = batch(held_out_cases)
    model.eval()
    before = evaluate(held_out)
    print(json.dumps({"before": before}), flush=True)
    model.freeze()
    lora = {"rank": 4, "scale": 8.0, "dropout": 0.0, "keys": ["self_attn.q_proj", "self_attn.v_proj"]}
    config = {"num_layers": 2, "lora_parameters": lora}
    linear_to_lora_layers(model, config["num_layers"], lora)
    model.train()
    optimizer = optim.AdamW(learning_rate=1e-4)

    def loss(model, tokens, last, sampled, advantage):
        logits = scores(model, tokens, last)
        log_probs = logits - mx.logsumexp(logits, axis=1, keepdims=True)
        selected = mx.take_along_axis(log_probs, sampled, axis=1)
        return -mx.mean(selected * advantage)

    update = nn.value_and_grad(model, loss)
    train_batches = [batch(train[offset:offset + 4]) for offset in range(0, len(train), 4)]
    started = time.perf_counter()
    reward_total = 0
    for step in range(24):
        tokens, last, targets = train_batches[step % len(train_batches)]
        logits = scores(model, tokens, last)
        sampled = mx.random.categorical(mx.broadcast_to(logits[:, None, :], (4, 4, 2)))
        rewards = (sampled == targets[:, None]).astype(mx.float32)
        # Leave-one-out baseline excludes the scored action from its baseline.
        baseline = (mx.sum(rewards, axis=1, keepdims=True) - rewards) / 3
        advantage = mx.stop_gradient(rewards - baseline)
        _, grad = update(model, tokens, last, sampled, advantage)
        optimizer.update(model, grad)
        mx.eval(model.parameters(), optimizer.state)
        reward_total += int(mx.sum(rewards).item())
    elapsed = time.perf_counter() - started
    model.eval()
    after = evaluate(held_out)
    adapter = dict(tree_flatten(model.trainable_parameters()))
    if not all(bool(mx.all(mx.isfinite(value)).item()) for value in adapter.values()):
        raise RuntimeError("adapter contains non-finite weights")
    if not any(bool(mx.any(value != 0).item()) for name, value in adapter.items() if name.endswith("lora_b")):
        raise RuntimeError("no LoRA update was observed")
    checkpoint = args.out / "adapters.safetensors"
    mx.save_safetensors(str(checkpoint), adapter)
    (args.out / "adapter_config.json").write_text(json.dumps(config, indent=2) + "\n")
    del model, adapter
    mx.clear_cache()
    model, _ = load(str(args.model.resolve()), adapter_path=str(args.out.resolve()))
    model.eval()
    if evaluate(held_out) != after:
        raise RuntimeError("reloaded adapter did not reproduce held-out measurements")
    with weights.open("rb") as base_weights:
        base_sha = hashlib.file_digest(base_weights, "sha256").hexdigest()
    provenance_path = args.model / "nomo-model-provenance.json"
    provenance = json.loads(provenance_path.read_text()) if provenance_path.is_file() else {}
    report = {
        "base_model": provenance.get("model", args.model.name),
        "base_revision": provenance.get("revision"),
        "prompt_set": args.prompt_set,
        "before": before, "after": after, "updates": 24, "rollouts": 384,
        "training_rewards": reward_total, "train_seconds": round(elapsed, 3),
        "checkpoint_sha256": hashlib.sha256(checkpoint.read_bytes()).hexdigest(),
        "base_sha256": base_sha,
        "mlx_peak_bytes": mx.get_peak_memory(),
        "train_sha256": hashlib.sha256(json.dumps(train).encode()).hexdigest(),
        "held_out_sha256": hashlib.sha256(json.dumps(held_out_cases).encode()).hexdigest(),
        "activation": "none",
    }
    (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report))


if __name__ == "__main__":
    main()
