"""Run one offline, binary MLX policy action without retaining model text."""

import sys
from pathlib import Path

import mlx.core as mx
from mlx_lm import load


def main():
    if len(sys.argv) not in (2, 3):
        raise SystemExit("usage: harness-mlx-policy-action.py <model-dir> [adapter-dir]")
    model_path = Path(sys.argv[1]).resolve()
    adapter_path = Path(sys.argv[2]).resolve() if len(sys.argv) == 3 else None
    prompt = sys.stdin.read()
    if not prompt:
        raise SystemExit("a synthetic policy prompt is required on stdin")

    model, tokenizer = load(
        str(model_path),
        adapter_path=str(adapter_path) if adapter_path else None,
    )
    template_options = (
        {"enable_thinking": False}
        if isinstance(tokenizer.chat_template, str)
        and "enable_thinking" in tokenizer.chat_template
        else {}
    )
    rendered = tokenizer.apply_chat_template(
        [{"role": "user", "content": prompt}],
        tokenize=False,
        add_generation_prompt=True,
        **template_options,
    )
    tokens = mx.array([tokenizer.encode(rendered, add_special_tokens=False)])
    encoded_actions = [
        tokenizer.encode(action, add_special_tokens=False)
        for action in ("A", "B")
    ]
    if any(len(action_ids) != 1 for action_ids in encoded_actions):
        raise SystemExit("the local tokenizer must encode A and B as single tokens")
    if encoded_actions[0][0] == encoded_actions[1][0]:
        raise SystemExit("the local tokenizer must distinguish A and B")
    action_ids = mx.array([action_ids[0] for action_ids in encoded_actions])
    scores = model(tokens)[0, -1, action_ids].astype(mx.float32)
    mx.eval(scores)
    sys.stdout.write("A" if int(mx.argmax(scores).item()) == 0 else "B")


if __name__ == "__main__":
    main()
