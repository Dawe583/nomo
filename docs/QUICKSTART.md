# Quickstart

Send a few MCP tool calls through NOMO, then read and verify the signed ledger.
This walkthrough uses a local fixture server. It needs no account, model
provider, API key or database, and it does not delete any real data.

The commands are for a POSIX shell on Linux or macOS. They were run on Linux
with Node.js 24.24.0 and pnpm 10.33.0. They were not run on macOS or Windows.

## 1. Get the code

You need Git, Node.js 24 or newer, and pnpm 10 (the repository pins 10.33.0).

```sh
git clone --depth 1 https://github.com/Dawe583/nomo.git
cd nomo
node --version
pnpm --version
pnpm install --frozen-lockfile
```

To get a `nomo` command available everywhere instead, install the latest
release as described in the [README](../README.md#install). Run the remaining commands from the repository root.

## 2. See a scripted approval

```sh
node scripts/src/moment.mjs
```

This simulation reviews two PostgreSQL delete requests with no database.
The first asks to delete 41,883 draft rows and is denied. The second asks to
delete two rows marked R3 (irreversible) and is approved, and the simulation
reports two rows deleted. Both decisions are scripted.

## 3. Send calls through the proxy

Create a temporary directory and copy the repository's
[fixture policy](../fixtures/e2e-policy.yaml) into it. This policy is only for
this demonstration.

```sh
NOMO_DEMO="$(mktemp -d)"
cp fixtures/e2e-policy.yaml "$NOMO_DEMO/policy.yaml"
./nomo policy validate "$NOMO_DEMO/policy.yaml"
```

The validator prints `Policy valid`. The
[fixture server](../fixtures/e2e-server.mjs) exposes `echo` and a simulated
`orders_delete`. Under this policy:

| Call            | Result                                                                                                         |
| --------------- | -------------------------------------------------------------------------------------------------------------- |
| `echo`          | Allowed. The fixture policy explicitly allows this unclassified read-only tool; NOMO still records it as `r3`. |
| `orders_delete` | Held for up to 5 seconds. If nobody decides, the hold expires and the call is refused.                         |
| Any other tool  | Denied by the final rule.                                                                                      |

Write the requests and send them to the proxy:

```sh
cat > "$NOMO_DEMO/requests.jsonl" <<'EOF'
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"quickstart","version":"1.0.0"}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"echo","arguments":{"text":"hello"}}}
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"unknown_tool","arguments":{}}}
{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"orders_delete","arguments":{"where":"id=1"}}}
EOF

./nomo run \
  --policy "$NOMO_DEMO/policy.yaml" \
  --upstream node \
  --args "$PWD/fixtures/e2e-server.mjs" \
  --ledger-dir "$NOMO_DEMO/ledger" \
  --approvals-dir "$NOMO_DEMO/approvals" \
  --workspace demo < "$NOMO_DEMO/requests.jsonl"
```

After about five seconds the proxy exits. It prints JSON-RPC lines, and their
order can differ from the request order:

- Request 2 lists the fixture tools.
- Request 3 returns `hello`.
- Request 4 returns an error saying the call was denied.
- Request 5 returns an error saying the call expired without a human decision.

Without redirected input, the same command waits for an MCP client on stdin.
`./nomo run` launches the same proxy as `node packages/proxy/bin/nomo-proxy.mjs`.
The proxy splits `--args` on commas, so an upstream argument cannot contain a
comma.

## 4. Read the ledger

```sh
./nomo feed --ledger "$NOMO_DEMO/ledger/demo.jsonl"
```

The proxy writes `<ledger-dir>/<workspace>.jsonl`. `nomo feed` needs the file
itself, not its directory. For this walkthrough the ledger has six entries:
three decisions (`allow`, `deny`, `hold`) and three resolutions (`allow:resolved`,
`deny:resolved`, `hold:expired`). Entries contain argument digests rather than
the raw arguments.

## 5. Verify the ledger

Before you trust a verification key, check the hash chain only:

```sh
node packages/verifier/verify-ledger.mjs "$NOMO_DEMO/ledger/demo.jsonl"
```

On a fresh machine, `./nomo verify --ledger "$NOMO_DEMO/ledger/demo.jsonl"`
also reports that the signatures were not checked. A result like this confirms
the chain, but not who signed it.

To check signatures locally, save the public half of your current signing key:

```sh
./nomo init --pin-verify-key
./nomo verify --ledger "$NOMO_DEMO/ledger/demo.jsonl"
./nomo export --ledger "$NOMO_DEMO/ledger/demo.jsonl" > "$NOMO_DEMO/ledger-bundle.jsonl"
PUBLIC_KEY_SPKI="$(cat "$HOME/.nomo/trust/verify-ed25519.spki")"
node packages/verifier/verify-ledger.mjs "$NOMO_DEMO/ledger-bundle.jsonl" --public-key "$PUBLIC_KEY_SPKI"
```

The last command prints `VERIFIED` and ends with `(signatures and hash links)`.

This step changes local trust settings under `~/.nomo/trust/`. If you already
have a verification key pinned or set through `NOMO_VERIFY_KEY`, keep your
existing configuration and use that public key instead. When no signing key is
configured, NOMO creates a development key in `~/.nomo/keys/`. Pinning trusts
whatever key is there at that moment, and both files belong to the same OS
user. For an independent review, give the reviewer the exported bundle and a
public key obtained through a separate trusted channel. The ledger is
tamper-evident, not tamper-proof. See [Operations](OPERATIONS.md).

## 6. Clean up

```sh
rm -rf "$NOMO_DEMO"
unset NOMO_DEMO PUBLIC_KEY_SPKI
```

This removes only the temporary walkthrough files. Your signing key and the
pinned verification key remain under `~/.nomo`.

## Next steps

- Read the starter rules in [the default policy](../policy/default.yaml)
  and the [policy reference](POLICY-REFERENCE.md) before connecting a real MCP
  server.
- Start the proxy with `--approvals-dir` and keep an MCP client connected to
  review holds with `nomo approvals --dir <dir>` and
  `nomo approve <holdId> --by <name> --dir <dir>`. Interactive approval was not
  run as part of this walkthrough.
- Open the terminal or local web interface as described in the
  [README](../README.md) and [handbook](HANDBOOK.md).
