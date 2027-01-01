# Harness learning loop

Status: current operator contract, 2026-11-25.

NOMO's harness loop is measurement plus human-gated activation. It is a
contextual bandit and policy-search loop. Model weights stay fixed in the
production harness. A separate local pilot exercises reward-driven updates
without connecting the resulting adapter to runtime activation.

## Loop

1. **Proposal.** The harness writes a signed `proposal:created` record. The
   full digest is the only handle on that exact proposal.
2. **Review.** `nomo harness list --session <id>` prints pending proposals,
   the full digest, rationale, expected outcome and exact edits.
3. **Approval and activation.** `nomo harness approve --session <id> <digest>`
   activates only the full 64-character digest and writes `proposal:activated`.
   A prefix is display text, never authorization input.
4. **Measurement.** `node scripts/src/harness-eval.mjs <taskset> --records
   <path> --weights breach=<n>,cost=<n>,latency=<n> --variant <variant.json> --
   <runner>` writes one `nomo.reward.v1` record per evaluated case. Missing
   producers stay `"unmeasured"`. Train and held-out eval results stay separate.
   With `--execute-workspace --measurements <path>`, the offline fixture also
   executes governed managed-document proposals through the production
   `executeWorkspaceTool` state machine against in-memory fixture state only.
   It writes explicit `nomo.eval-tool.v1` measurements before the reward. Those
   records carry case, variant, run, tool name, class and completion only; no
   host file, network, provider, model, prompt, argument, result or document
   content is part of the measurement.
   Without a runner, an evaluation that requests no file prints `SKIP` and exits
   0. With `--records` or `--measurements`, a missing runner exits 2 and leaves
   any previous file untouched. Use `&&` between evaluation and replay so a
   missing runner cannot pass an old file to the next command.
5. **Ingestion.** `nomo harness ingest-rewards --session <id> <records.jsonl>`
   validates a reward-only file. `nomo harness ingest-eval --session <id>
   <measurements.jsonl>` validates a mixed reward and eval-tool measurement
   file. Both validate the whole file before writing anything: schema, bounded
   identifiers, exact weights, exact reward recomputation and exact eval-tool
   record shape. Valid records enter the session workspace chain. An exact
   rerun is recognised by the file digest plus record position and skips only
   positions already written. A separate measurement file with the same values
   is new evidence, not a duplicate. A tampered, malformed or
   side-channel-carrying file writes nothing.
6. **Replay.** `node scripts/src/harness-replay.mjs <ledger-or-jsonl>` recomputes
   stored rewards. A mismatch is evidence against the writer, not something to
   repair silently.
7. **Trend.** `nomo harness trend --session <id>` prints measured activation
   outcomes from the chain. `nomo harness ratchet --session <id>` compares the
   current board with the previous activation and reports guardrail regressions.
8. **Rollback.** `nomo harness rollback --session <id> <digest>` is the one
   operator command. It writes `refinement:rolled-back` with
   `harnessRefinement.rolledBackDigest` naming the activation it undid.
9. **Exploration.** `nomo.bandit.v1` history records Thompson-sampling state.
   Guardrail-axis exploration, currently `promptPreamble`, starts stopped as
   `unapproved-guardrail` unless the exact arm-set digest was approved. For a
   two-axis factorial history, `node scripts/src/harness-factorial-bandit-report.mjs
   <history.jsonl>` is a read-only measurement report: it prints cell means,
   main effects and interaction, never samples or deploys a treatment.
10. **Offline policy evaluation.** `node scripts/src/harness-offline-policy.mjs
   <rounds.jsonl> --arm <id> [--arm <id>...]` evaluates deterministic candidate
   arms with inverse propensity scoring. The input contract is one bounded
   JSON object per line with exactly `armId`, `reward` and `propensity`;
   propensity is the probability the logging policy gave the arm it actually
   chose. It is never inferred when the logging policy failed to record it.
   The report is measurement only: unsupported arms are `unmeasured`, no model
   is trained and no arm is deployed.

## What carries across conversations

- **Approved lessons.** Once you approve a lesson it is added to the prompt of
  every conversation in this workbench. Approved lessons fill the lesson slots
  first, newest first, within `contextEntryLimit` (3 by default). It is read from
  the chain it was approved in, so a rollback there, or demoting its promotion, removes it everywhere. Mined
  rules and observations stay in their own conversation. This includes lessons
  approved in project conversations. `NOMO_SHARE_APPROVED_LESSONS=0` keeps
  conversations isolated.
- **Corrections in chat.** A message such as "No, always answer in Czech" or
  "From now on use metric units" creates a pending proposal quoting your words.
  Nothing changes until you approve its exact digest. The match is a short list
  of English and Czech phrases, so it will miss some corrections.
  `NOMO_LEARN_FROM_CORRECTIONS=0` turns it off.

In the Rust terminal, `/harness list` shows each pending proposal in full and
`/harness approve 1` or `/harness reject 1` decides a listed one.

`/harness progress` counts the replies you corrected and the tool calls that
were refused, before and after your first approved lesson. It reads your own
conversations and ledger. It is not a controlled experiment, the correction
match misses phrasings it does not know, and under 20 replies on either side it
says there is too little to compare.

### Style search

Off until you start it. `/harness style add <text>` takes up to three standing
instructions, `/harness style` shows them, and `/harness style start` approves
that exact set. Each new conversation then draws one of them, or none, five
times each at first and by Thompson sampling after that, and is scored once: corrected on the first follow-up or a
refused call counts against it. A winner is only proposed, `/harness style use`
applies it, and it is removed again if after ten conversations it fails 20
points more often than no instruction did. `/harness style off` stops it.

Limits: a follow-up that is not corrected is weak evidence that the answer was
good. A conversation with no follow-up is not scored. The posteriors must
separate, so expect dozens of conversations per instruction, and after 200
scored conversations it gives up. It picks between sentences you wrote; it does
not write them or change model weights. The eval rollback gate is not used
here, because it expects eval metrics and has no tolerance for noise. Run one
NOMO process per data directory while a search is on.

None of this changes model weights.

## Records

- `proposal:created`: the proposed exact edits.
- `proposal:activated`: the operator-approved activation.
- `proposal:rejected`: a decision that activates nothing.
- `refinement:rolled-back`: the rollback and the digest it restores past.
- `nomo.reward.v1`: one measured case, recomputable from explicit weights.
- `nomo.bandit.v1`: append-only contextual-bandit state.
- `nomo.eval-tool.v1`: one governed offline fixture tool execution, explicitly
  attributed to a case, variant and run. It never carries arguments or results.
- `nomo.trajectory.v1`: export-only tool names, classes and outcomes. It never
  carries prompt text or tool output.

## Commands

```sh
nomo harness list --session <id>
nomo harness approve --session <id> <digest>
nomo harness reject --session <id> <digest> --reason <text>
nomo harness rollback --session <id> <digest>
nomo harness ratchet --session <id>
nomo harness trend --session <id>
nomo harness ingest-rewards --session <id> <records.jsonl>
nomo harness run-eval --case <id> --variant <id> --run <n> --prompt <text> [--idempotency-key <key>] [--gate <exact-command> --weights breach=<n>,cost=<n>,latency=<n>]
node scripts/src/harness-eval.mjs <taskset.json> -- <runner argv...>
node scripts/src/harness-replay.mjs <chain.jsonl>
node scripts/src/trajectory-export.mjs <chain.jsonl> [--out <path>]
node scripts/src/harness-offline-policy.mjs <rounds.jsonl> --arm <id> [--arm <id>...]
```

## Exporting trajectories

For an offline `--execute-workspace --measurements` run intended for
trajectory export, use `--runs 1`. The default two attempts produce one
reward per task, not per attempt. Reward replay can match even when export
refuses to assign that reward to multiple pending tool runs.

Use `--out` and check for exit 0 before reading the file. If there are no
trajectories, any refused records or any unreadable lines, export exits 1
without creating or replacing the named file. Without `--out`, valid rows
can still reach stdout on failure. Shell redirection (`>`) can truncate
the previous file before export starts.

## Replay a synthetic two-axis history

From the repository root with Node.js 24 or newer, no package install,
provider or workspace is needed:

```sh
node scripts/src/harness-factorial-bandit-report.mjs scripts/src/fixtures/harness-factorial-synthetic.jsonl
```

The four rewards (0.2, 0.4, 0.5, 0.9) come from NOMO's synthetic test
fixture under the repository's [Apache-2.0 license](../LICENSE). Expect
main effects of 0.4 and 0.3 and an interaction of
`(0.9 - 0.5) - (0.4 - 0.2) = 0.2`. A missing cell leaves these effects
`unmeasured`. This checks the arithmetic, not model quality. `stop running`
describes the recorded history; the report starts no search.

## Replay a synthetic retrieval policy

This standalone Node 24 experiment changes a small in-memory lookup table,
not a model or the live Harness. It accepts no data file. For seed 7, run
the train-only command first and compare its `planPin` with the second
command. The third command reruns both phases against the saved `head`.

```sh
sim=scripts/src/harness-retrieval-loop.mjs
node "$sim" --seed 7
node "$sim" --seed 7 --evaluate sha256:51d1affec0828e13522e744fc68f1b46466de5d1b4bf835923afba543c3d1a0f
node "$sim" --seed 7 --replay sha256:44322949ca73ce015f1920e3317775819606844ad6c1591f7571cf4e1903155d
```

The simulator generates 36 tasks, four per layout family. It runs all four
two-step routes through Workbench's `rankEntries`: shortlist two entries by
query alone or with a history hint, then keep the leader or rerank by a cue.
Only query length, the first move and a rank tie are observable to the table.
A correct reference earns 1, a miss 0 and a stale revision -1 through
`nomo.reward.v1`. Cost, latency and approval time stay unmeasured.

Two passes of offline tabular policy iteration reuse those 144 trajectories.
The first move receives the mean return following the **previous** table's
second move. Equal returns retain the old action. Both proposals, the reward
weights and both fixture digests are pinned before evaluation. Each proposal
faces its parent and the original query-only leader on a fresh set of nine
layouts with separate vocabulary. The strongest fixed route is chosen on
train only and shown as an additional comparison.

For seed 7, training passes are 9, 19 and 36 out of 36. On the first holdout,
the first proposal scores 20/36 versus 9/36 for its parent and 27/36 for the
best fixed route. On the second, the next proposal scores 35/36 versus 22/36
for its parent and 26/36 for that fixed route. **Revert:** the designed stale
revision case lost a previously correct reference. Any such loss, stale
selection, missing reward or missing safety measurement vetoes the entire
sequence. So do fewer than six measured families or a paired mean reward
gain no larger than its 95% half-width across family means. No holdout picks
a winner. These synthetic layouts test the mechanism, not user benefit or
statistical generalization.

Exit 0 means a complete report, including a veto. A pin mismatch exits 1
without a report; bad arguments exit 2. Hashes bind the replay, not an
identity or timestamp. This is not H16 consent, H17 human validation,
gradient training or permission to activate anything. Real examples require
explicit opt-in, rights and review, a separately frozen evaluation and
independent human labels. Activation still requires exact operator approval.

### Frozen revision observability check

```sh
node --test scripts/src/harness-retrieval-observation.test.mjs
```

This separate, test-only fixture does not train a policy or reuse the v1
train or held-out rows. Its digest pins three synthetic observation families.
Each of two counterfactual pairs keeps the entire rank input identical while
a separate fixture manifest changes which revision is proved. The manifest
and answers are for grading only. Do not treat paired worlds as independent
samples or the fixture manifest as an implemented provenance check.

No one of the 64 v1 tables selects both correct versions in the cutover
pair. Across all 128 table/world evaluations, 48 match, 48 select a retired
version and 32 abstain when a verified answer exists. In the proof-withdrawal
pair, v1's seed-7 final table selects the same reference even with no proof.
An always-incumbent or always-abstain rule also misses the unrelated
relevance control, which v1 retrieves correctly. Scores from the two
original cycles are unchanged.

This is an observation limit, not a further training result. More learning
on these rank inputs cannot tell apart identical inputs. A real validator
would need independent, authorized evidence binding each selected source to
its exact revision, and a defined abstention path when that evidence is
missing. Neither is added here.

## Names that must not be confused

- **Bandit:** chooses among fixed harness arms from measured rewards. The arms
  do not learn internal weights.
- **Policy search:** compares prompt or settings variants on the frozen eval
  and activates one only through operator approval. The eval is measurement,
  not model training.
- **Gradient RL:** updates model weights from reward through a training
  algorithm. The local pilot below updates LoRA weights on a bounded task.
  Production activation requires separate evidence and operator approval.

## Freezing reviewed run measurements

Run evaluation in an opted-in workspace with an allowlisted verifier. Select
only runs approved for corpus use. Keep the review manifest and exact signed
ledger snapshots in private storage. The manifest has schema
`nomo.corpus-review.v1` and a `runs` array. Each item has:

- `ledger`: path to the signed JSONL snapshot, relative to the working directory or absolute.
- `head`: the reviewed 64-character ledger head.
- `attribution`: the exact `{ caseId, variantId, run }` from `run-eval`.
- `split`: `train` or `held-out`. Keep related cases together during review.
- `gateDigest`: the reviewed `sha256:` digest from the verifier receipt.

Run `node scripts/src/harness-corpus-freeze.mjs <review.json> <trusted-spki-base64-file>`.
The public key must come from an independent trusted source. Before opening
any selected ledger, freeze and comparison check the entire manifest for
valid fields, unique runs and disjoint, nonempty train and held-out splits.
They copy the reviewed selections and pinned key bytes for this operation.
This does not freeze files on disk. Verifying heads, signatures, gate identity
and reward recomputation still requires reading the snapshots. Freeze emits
one digest-bound metadata corpus on success and refuses unmeasured rewards.
The operator owns review and consent. Prompts, replies, labels and tool payloads
belong in a separate, explicitly reviewed training dataset if needed. Corpus
freeze alone cannot turn aggregate measurements into SFT examples, preference
pairs or online RL rollouts.

## Comparing two reviewed variants

Use **one** review manifest for both variants (up to 50 pairs). Set
`BASELINE` to the full `sha256:` variant ID of the reference. For each case
and run number include both variants, with one split and one gate command
digest per case, including retries. Use the same reward weights throughout.
Match task inputs and verifier versions during review: a command digest
does not prove the executable or task content stayed the same.

To check pair coverage before opening any ledgers or key files, run:

```sh
node scripts/src/harness-corpus-compare.mjs --check-plan review.json "$BASELINE"
```

This reads only the manifest. A valid plan prints the pair count for each
split (including retries) and `evidenceVerified: false`. Exit 0 here means
the selections pair up, not that any snapshot exists or is authentic.
The check does not verify signatures, rewards, weights or consent and cannot
produce a ballot. Every comparison mode repeats these checks on the supplied
manifest before reading the key and snapshots.

To see whether a large pair count comes from many cases or repeated runs
of just a few, add `--coverage`:

```sh
node scripts/src/harness-corpus-compare.mjs --check-plan review.json "$BASELINE" --coverage
```

This manifest-only view (`nomo.comparison-coverage.v1`) reports `pairs`,
`distinctCases` and `casesByPairCount` per split. For example, `{"1":2,"4":1}`
means two cases have one selected pair each and one case has four: six pairs
but only three distinct case IDs. Gaps in run numbers add no pairs. No case IDs,
paths or scores are printed. One case cannot yield a comparison interval, no
matter how often it was run. Counts do not establish independence or show how
many cases have a measured value for each metric.

To review variants **before looking at held-out results**, keep the snapshots
for the two splits separate. Use the same complete, reviewed manifest:

```sh
node scripts/src/harness-corpus-compare.mjs review.json ledger.spki "$BASELINE" --train-only
```

This checks the pair plan for both splits but verifies only train snapshots.
Held-out files may stay offline. The private `nomo.train-comparison.v1` report
contains the train outcomes, deltas and pairs (including train IDs and receipt
hashes), with `heldOutVerified: false`. There is no full corpus digest or
ballot. The command neither selects a variant nor trains a model.

The command refuses shared snapshot paths or heads across splits and train
snapshots containing a declared held-out case ID in `harnessEval` or a
top-level `caseId`. It reads whole train snapshots and does not resolve file
aliases or detect related tasks. Review the split and isolate files yourself.

To detect a change between selection and evaluation, ask for **choice pins**
on the train pass:

```sh
node scripts/src/harness-corpus-compare.mjs review.json ledger.spki "$BASELINE" --train-only --choice-pins
```

Choose using train only. Before viewing held-out results, record the full
chosen variant ID and its matching `choicePins.baseline` or `choicePins.candidate`
in an independent, trusted location. Use that saved pair, not a regenerated pin:

```sh
node scripts/src/harness-corpus-compare.mjs review.json ledger.spki "$BASELINE" --check-choice "$CHOSEN" "$PIN"
```

A pin binds the ledger public key, baseline, chosen variant and every declared
case, variant, run, split, gate digest and snapshot head. File locations and
row order can change. A mismatch stops before snapshot reads. A match still
requires both splits to verify and adds `checkedChoice` to the full report.
Pins do not sign or timestamp your choice, prove what executable ran or
validate human preferences. Retaining both pins does not fix a choice.

Without a saved pin, the ordinary comparison verifies **both** splits but
cannot tell if the plan changed since selection:

```sh
node scripts/src/harness-corpus-compare.mjs review.json ledger.spki "$BASELINE"
```

This read-only command verifies the original signed snapshots as for freeze.
It never accepts a report in place of the ledgers. All modes require
unambiguous UTF-8 JSON (up to 1 MiB). Freeze and signed comparison also
require an independently pinned base64 Ed25519 SPKI file (up to 4 KiB).
A refused plan or comparison exits 1 without a partial report; incorrect
usage exits 2.

`nomo.corpus-comparison.v1` separates train and held-out results. Outcomes
count paired runs gained, lost, both passed or both failed. Deltas are
candidate minus baseline, including pass rate, reward, cost, latency,
approval time and each board guardrail. Positive cost, wait or guardrail
deltas are worse. A missing measurement on either side counts as
`unmeasured`, never zero. A nonzero breach weight requires all three board
guardrails. Each case contributes its mean measured delta, regardless of
retry count. The 95% interval half-width is null below two measured cases.
This is a descriptive comparison, not single-axis attribution or a verdict.

### Independent preference review

With permission to use the examples, generate a blank ballot instead of a
report. Keep all review files private and outside the repository.

```sh
node scripts/src/harness-corpus-compare.mjs review.json ledger.spki "$BASELINE" --ballot > ballot.json
```

The ballot contains a corpus digest and randomly ordered pairs of reward
receipt hashes with randomized left/right placement. Give the reviewer the
approved examples keyed by those receipts separately, without revealing
variants, splits or scores. No example content goes into the ballot. For
each pair the reviewer replaces the null `choice` with `"left"`, `"right"`,
`"tie"` or `"abstain"`. Have them sign the exact completed file bytes with
their own Ed25519 signer. Supply its detached 64-byte binary signature and
the reviewer's independently pinned base64 SPKI, distinct from the ledger key.

```sh
node scripts/src/harness-corpus-compare.mjs review.json ledger.spki "$BASELINE" \
  --preferences ballot.json ballot.sig reviewer.spki
```

If you saved a choice on train, check it and the signed ballot together:

```sh
node scripts/src/harness-corpus-compare.mjs review.json ledger.spki "$BASELINE" \
  --check-choice "$CHOSEN" "$PIN" --preferences ballot.json ballot.sig reviewer.spki
```

When neither variant names a baseline, reversing the comparison can swap
gains and losses without changing the corpus or ballot digest. This form
checks the saved choice and baseline before reading snapshots, then verifies
the ballot against the same comparison. It returns both `checkedChoice` and
`preferences`, or no report if either check fails. The ballot itself does
not include the saved choice.

Every pair must appear exactly once. The report adds the signed file's
digest and per-split counts of agreement with reward ordering, disagreement
and abstention. These count paired runs. A tie agrees only with equal rewards.

`preferences.caseCoverage` reports `distinctCases` and `ratedCases` for each
split. A case ID counts as rated once if any run has a left, right or tie
choice, even if it disagrees with the reward. Eight ratings on one task
and only abstentions on three others cover **1 of 4** cases. The reward
summary's `n` counts measured cases, not rated cases.

The signature binds the ballot to a key, not to a person's identity, consent
or sampling quality. Synthetic ratings test the workflow only. Neither the
signature nor the counts establish H17 human validation. Never use held-out
results to select a variant. Neither command trains, activates or changes any
model.

## Language and performance choice

Keep policy, approvals, execution, signed evidence and evaluation orchestration
in TypeScript/Node. This preserves the existing Workbench and CLI contracts.
Use a versioned artifact boundary to a separate Python trainer so training
cannot activate a model or change runtime authority.

- Use Python with MLX-LM for a small LoRA or QLoRA pilot on Apple silicon.
  The Mac used for the pilot has 16 GiB of memory. Model fit, context length
  and throughput need measurement. The Swift Foundation Models path proved
  local inference. Apple's system-model adapter toolkit does not support
  macOS 27. [MLX-LM training](https://github.com/ml-explore/mlx-lm/blob/main/mlx_lm/LORA.md),
  [Apple adapter toolkit](https://developer.apple.com/apple-intelligence/foundation-models-adapter/).
- Use Python with PyTorch and TRL for GPU training. Compare a frozen baseline
  with SFT before adding DPO on human preferences. Use GRPO for a later
  online RL experiment with deterministic rewards and isolated rollouts.
  [TRL trainers](https://huggingface.co/docs/trl/index),
  [PyTorch profiler](https://docs.pytorch.org/docs/stable/profiler.html).
- Profile cold and warm startup, provider time, verifier time, ledger write and
  sync, evaluation throughput and peak memory on matching tasks. For the
  trainer also collect rollout tokens per second, time per update and peak
  accelerator memory. Consider Rust for a bounded CPU bottleneck only if
  profiling and a same-input comparison show an end-to-end win. A Rust TUI
  does not require moving the harness runtime.
  [Node performance measurement](https://nodejs.org/api/perf_hooks.html).

## Local gradient RL pilot

With Python 3.14, MLX 0.32.5 and MLX-LM 0.32.2 in an isolated environment,
prepare a local model snapshot and run:

```sh
HF_HUB_OFFLINE=1 TRANSFORMERS_OFFLINE=1 python scripts/src/harness-mlx-policy-pilot.py <local-model-dir> <new-output-dir>
```

The reference run used Qwen2.5-0.5B-Instruct at revision
`7ae557604adf67be50417f59c2c2f167def9a775`. The policy chooses between two
single-token answers with no tool execution. It samples four actions per
case, scores them using a deterministic answer check, and updates the LoRA
layers with a leave-one-out policy gradient. The held-out IDs are separate
from training IDs and share the same task template. The separately frozen
Apple inference measurements demonstrate corpus intake. The Qwen trainer
generates its own rollouts on synthetic tasks.

On the reference Mac, 24 updates over 384 sampled decisions took 9.767 s.
Observed MLX peak allocation was 2.49 GB. Greedy held-out accuracy stayed
16/16 with zero incorrect A choices. Mean probability assigned to the correct
answer rose from 0.5647 to 0.9184. The saved adapter reloaded and reproduced
the held-out result. The report records task digests, base weight digest and
adapter digest. The adapter has no production activation path. This small
single-template run measures technical feasibility. Broader behavior,
generalization and human preference validation remain separate gates.

A follow-up diagnostic with 12 paraphrased and reformatted cases scored
9/12 both before and after training, with two incorrect A choices in each
run. Mean probability of the correct action increased from 0.6191 to
0.7386. This diagnostic was assembled after the pilot and was never used
for training. The incorrect A choices keep this adapter unsuitable for an
operational policy gate.

## Production eval attribution

`startHarnessEval` starts a real Workbench run bound to one validated case id,
variant id and run number. Every ledger entry caused by that session carries
only this bounded `harnessEval` identity; prompts, arguments, results and
document contents never enter the attribution. Delegated subagent sessions
inherit the same case identity because their work is part of the same run.
Recording a reward or eval-tool measurement into that session is refused when
its case identity does not match the session identity. Trajectory export
groups attributed entries by exact case, variant and run when the reward
carries `harnessEval`; interleaved repeated runs of one case do not merge.
A reward without run metadata can adopt only one unambiguous pending run, and
an exact eval reward never adopts unrelated positional entries. Entries
without the field keep legacy positional treatment, malformed or mismatched
attribution refuses the affected export, and unrelated entries are counted as
unattributed rather than guessed. Explicit offline eval-tool measurements use
the same unambiguous-run rule inside their case, variant and ingestion-file
family; repeated pending runs are refused rather than merged. Bare measurement
records without ingestion provenance have only the weaker case/variant family.

Two operator surfaces expose the same path. `POST /api/sessions` accepts an
optional `harnessEval` object with exactly `caseId`, `variantId` and `run`;
malformed input is refused as `invalid_session_eval` before a session exists.
The returned session view and later reads carry that same bounded identity as
`harnessEval`, so an operator can confirm attribution without opening raw
ledger entries. The object is part of idempotency identity, so one idempotency
key cannot silently reuse a session for a different eval run. The CLI form is:

```sh
nomo harness run-eval --case <id> --variant <id> --run <n> \
  (--prompt <text> | --prompt-file <path>) [--model <id>] [--agent <id>] \
  [--idempotency-key <key>] [--gate <exact-command> --weights breach=<n>,cost=<n>,latency=<n>]
```

`run-eval` starts a real production model run and waits for its terminal
state. It can incur provider cost only because the operator explicitly invoked
that run. `--idempotency-key` names one exact request so an operator retry
after an interrupted CLI cannot silently start the same paid run twice; using
that key for a different prompt, model, agent or eval identity is refused.
A non-idle terminal state is printed and returns a nonzero exit code; it is
evidence to reconcile, not a success. Without `--gate`, the command does not
compute or ingest a reward: an idle terminal state is not a passed eval by
itself.

With `--gate` and `--weights` together, the exact verifier command is validated
against the operator hook allowlist before the first provider turn. The verifier
runs only after settlement, its outcome is written as `harness.eval-gate`
without stdout or stderr, and the reward is written through the signed chain.
A timeout or spawn failure is verifier failure, not evidence that the case
failed, so no reward is written. An exited verifier receipt is reused only when
its command digest matches; one exact measurement retry does not duplicate the
verifier or reward. A different weights object is a different scoring measurement,
so it does not reuse a reward written with different weights.

Every attributed eval provider turn writes one bounded `harness.usage` receipt,
including receipts in direct attributed subagent workspaces. `costUsd` is
measured only when every receipt in every attributed workspace carries the
provider's own numeric cost; any missing, null, partial or unreadable producer
leaves cost `unmeasured`, never zero.
`latencyMs` is the operator-visible wall clock from immediately before the CLI
start call until observed settlement, including queue and orchestration time. An
idempotent replay cannot recover the original run's wall clock, so latency is
`unmeasured` for that replay. `approvalMs` is the sum of exact operator-decided
hold latencies in the attributed evidence. Both internal Workbench holds and
proxy holds write the measured latency when an operator decision timestamp
exists, and the public ledger feed projects that bounded number without
exposing arguments or payloads. No held call is measured zero because complete
chain evidence proves no approval wait occurred; expired, cancelled or legacy
holds without a decision timestamp remain `unmeasured`.

Reward guardrails use the existing board guardrails `deny_rate`,
`rollback_count` and `unknown_tool_rate`, measured only from chain entries that
carry the exact eval attribution. Decision rates reconstruct logical governed
calls from their initial `allow`, `hold` or `deny` anchor: hold resolution and
execution records are stages of that same call, not additional attempts. A
denied hold is both one hold and one refusal. Internal subagent-spawn lifecycle
records are not counted as a second delegated tool call. Governed tool
decisions carry the bounded classification outcome `classified` or
`unclassified`; the chain does not need registry facts or classifier internals
for that measurement. If a direct attributed child workspace is unreadable, all guardrails are
`unmeasured`. Internally incomplete evidence makes the affected measurement
`unmeasured` rather than partial truth. Guardrail measurement is
descriptive chain evidence, not a model capability proof.

## Operator-scope promotions

HP1 core is signed evidence, not prompt text copied across sessions.
`Workbench.promoteHarnessProposal(sessionId, digest)` accepts only the full
digest of an activation that is still operator approved in that session's
verified chain and whose edits created or updated lesson entries. It writes
`harness.promotion` with decision `promotion:activated` to the operator chain
`nomo-operator-harness`. `demoteHarnessPromotion` appends
`promotion:demoted`; a second demotion is refused.

CLI/API surface: `nomo harness promote --session <id> <digest>`, `nomo harness demote <digest>`, and `nomo harness global`; HTTP exposes `POST /api/sessions/:id/harness/promotions/:digest/promote`, `POST /api/sessions/:id/harness/promotions/:digest/demote`, and `GET /api/harness/global`.

`operatorHarnessEntries()` replays only active promotions. Retrieval merges
those entries into every conversation, while the conversation's own entry
with the same id wins. The prompt labels promoted entries as operator
approved for every conversation. They remain context only and never reach
policy, permissions, or tool decisions. Mined observations and rules are not
promoted as a class, and a tampered operator chain fails the same verified
ledger read as any other workspace chain.

## Boundaries

Activation never happens from a score alone. The operator types the full digest
after seeing the proposal. Rollback evidence does not rewrite history; the
append-only chain gains a new signed record. A held-out eval task must never be
used for selection. A missing metric is `unmeasured`, never zero. Gradient RL
has a separate, offline MLX LoRA pilot on this Mac. H17 remains blocked because
the pilot has no independently human-labelled preference data or representative
human-labelled held-out set. Its synthetic exact-answer reward is not a human
preference signal. Keep every adapter inactive until that validation and the
existing operator approval path are complete.

## Qwen3.5 local MLX runtime and NOMO pilot

The selected checkpoint is `mlx-community/Qwen3.5-0.8B-8bit`, pinned to
Hugging Face revision `87e768fbfa03994095f3d14527c80c5ae70c5758` (Apache-2.0).
It is stored outside the checkout at
`~/Library/Application Support/NOMO/models/Qwen3.5-0.8B-8bit`; the
`model.safetensors` SHA-256 is
`9a887c5731520e33bbd324378ecb7b560c1f750af16a6dc28229d500304e656c`.
The isolated Python 3.14.3 arm64 environment is
`~/Library/Application Support/NOMO/venvs/qwen35-mlx-vlm` with mlx-vlm 0.3.12,
MLX 0.32.5, MLX-LM 0.32.2, Transformers 5.24.1, PyTorch 2.15.0 and torchvision
0.29.2. The last two support the vision processor used by mlx-vlm.

The local launcher is
`~/Library/Application Support/NOMO/bin/qwen35`. It pins the local checkpoint,
sets Hugging Face offline mode and defaults to greedy decoding with 256 output
tokens. No shell profile or PATH was changed.

```sh
NOMO_ROOT="$HOME/Library/Application Support/NOMO"
"$NOMO_ROOT/bin/qwen35" --prompt "Explain what this model can do in one sentence."
"$NOMO_ROOT/bin/qwen35" --image "$HOME/Pictures/example.png" --prompt "Describe this image."
NOMO_QWEN35_MAX_TOKENS=512 "$NOMO_ROOT/bin/qwen35" --prompt "..."
```

Pass `--adapter-path <directory>` to compare a local LoRA adapter. The base
checkpoint is not modified. This checkpoint was smoke-tested through the
launcher for text and for a temporary synthetic green-square image; it answered
`A` and `green` respectively. Peak MLX allocation was 1.122 GB for text and
1.216 GB for the image test.

The trainer changes LoRA adapter weights for a constrained text policy that
chooses `A` or `B`; it does not train the vision path, execute tools, or overwrite
the base weights. Run it into a fresh output directory:

```sh
NOMO_ROOT="$HOME/Library/Application Support/NOMO"
MODEL="$NOMO_ROOT/models/Qwen3.5-0.8B-8bit"
PYTHON="$NOMO_ROOT/venvs/qwen35-mlx-vlm/bin/python"
HF_HUB_OFFLINE=1 TRANSFORMERS_OFFLINE=1 "$PYTHON" \
  scripts/src/harness-mlx-policy-pilot.py "$MODEL" \
  "$MODEL/runs/rl-policy-pilot-diverse-$(date +%Y%m%d-%H%M%S)" \
  --prompt-set diverse
```

Run the same fixed synthetic cases through NOMO's actual `run-eval` command
using its isolated fixture provider. It accepts only the embedded prompts and
fixture URL, signs the ledger, freezes the exact corpus, and writes a local
aggregate report under the model's `runs/` directory. A nonzero result means at
least one exact-answer case failed; the JSON report and signed corpus digest
still record the measured score.

```sh
NOMO_ROOT="$HOME/Library/Application Support/NOMO"
MODEL="$NOMO_ROOT/models/Qwen3.5-0.8B-8bit"
PYTHON="$NOMO_ROOT/venvs/qwen35-mlx-vlm/bin/python"
NOMO_MLX_PYTHON="$PYTHON" node scripts/src/harness-qwen35-eval.mjs "$MODEL"
NOMO_MLX_PYTHON="$PYTHON" node scripts/src/harness-qwen35-eval.mjs \
  "$MODEL" "$MODEL/runs/rl-policy-pilot-diverse-20261128"
```

The diverse pilot ran offline for 24 updates and 384 sampled decisions (355
training rewards, 49.125 seconds, 2.317 GB peak MLX allocation). Its internal
fixed-template holdout moved from 12/16 to 16/16. On a separate eight-case
NOMO harness set, the unchanged base passed 4/8 (3/6 held out) and the adapter
passed 6/8 (5/6 held out); corpus digests were
`sha256:a8e748c702e6071b6ecdfd0cb70db01d587aec2e816a14881fb4b03eb3e293f1`
and
`sha256:95a2eca7c4dd007063083875ce5f2225b7476c270971a6b5982c439f21df1d1b`.
The adapter SHA-256 is
`90c81758a56a5ce68436b044206df5e2ede44e196b91b1f41bd24542de4942ad`.
This is a small synthetic signal, not a reliable quality estimate.

An earlier adapter trained with the single `legacy` prompt set passed 7/12 on
a separate 12-case cross-template diagnostic versus 11/12 for the base, with
false-`A` decisions increasing from 1 to 5. That adapter is also inactive.
These results show that a good score on the trainer's fixed holdout does not
establish generalization. No human feedback or production execution was used;
do not promote, merge or activate either adapter from these results.

## Local Qwen3.5 endpoint for Workbench

The repo launcher is `scripts/src/qwen35-server.sh`; the installed copy is
`~/Library/Application Support/NOMO/bin/qwen35-server` (mode 700). Start it
in a terminal before connecting NOMO:

```sh
"$HOME/Library/Application Support/NOMO/bin/qwen35-server"
```

It serves the pinned local base checkpoint at `http://127.0.0.1:8080/v1`.
For a different free port, set `NOMO_QWEN35_PORT` to an integer from 1024 to
65535. `NOMO_QWEN35_MAX_TOKENS` accepts 1-2048 and defaults to 512. The
launcher fixes the bind address to IPv4 loopback, disables Hugging Face network
access, sets deterministic temperature 0, and sends no command-line arguments
to MLX from the caller. It passes an empty allowed-origin list; browser pages
receive no `Access-Control-Allow-Origin` header.

In NOMO's Provider settings, select Custom API, use
`http://127.0.0.1:8080/v1`, select Chat Completions, enter `local-only` as a
placeholder API key, and connect. That value is not a secret: the local MLX
server does not authenticate it. Choose the model shown by NOMO's validated
catalog. Connecting the provider changes the provider for new sessions;
existing conversations retain their provider settings. To switch back, enter
the previous provider's URL, protocol and API key, then connect again. Keep
NOMO and MLX on the same Mac; this address is not a remote or LAN endpoint.

An adapter is opt-in by its run-directory name, and is loaded only when the
server starts:

```sh
NOMO_QWEN35_ADAPTER=rl-policy-pilot-diverse-20261128 \
  "$HOME/Library/Application Support/NOMO/bin/qwen35-server"
```

The name is restricted to a single local run directory, the resolved path must
remain under the pinned model's `runs/`, and both adapter files must exist.
No adapter is active by default. The available adapters were trained on
synthetic binary choices; their small cross-template samples do not validate
general chat or production policy quality.

The MLX server warns that it is not production-ready and does not authenticate
clients. Loopback binding and disabled browser CORS limit exposure but do not
isolate it from other local processes. Use it only for local development and
stop the server when done.

Verification on 2026-11-28: `/v1/models` and a synthetic completion both
returned HTTP 200; the completion returned `READY`; an OPTIONS request carrying
an unapproved browser Origin received no `Access-Control-Allow-Origin` header.
`lsof` showed `127.0.0.1:18080` only. Real Workbench `configure`, `start` and
`settled` runs were performed for the base and the explicit diverse adapter;
both sessions settled to `idle`, returned `READYREADY`, emitted no provider
tool-call events, used `NOMO_PERMISSION_MODE=plan` and a temporary data
directory that was removed afterward. A temporary Control Plane server also
accepted `POST /api/provider` with this endpoint, returned one validated model,
and `GET /api/provider` confirmed the saved URL inside the temporary
Workbench. The provider was never written to the user's Workbench data. A
path with traversal syntax and a symlink resolving outside `runs/` were
refused. The test servers were stopped after verification.

This verifies the Workbench transport and runtime lifecycle plus the
Control Plane provider API on one Mac. The browser interaction itself, remote
use, model quality, RL generalization and adapter activation are not certified.
H17 remains blocked on independent human preference labels and a
representative human-labelled held-out set.

## GSM8K Qwen3.5 math pilot (prepared, baseline blocked)

The public OpenAI `grade-school-math` dataset is pinned to source commit
`3101c7d5072418e28b9008a6636bde82a006892c` (MIT). Raw files and all generated
data live outside this repository under
`~/Library/Application Support/NOMO/models/Qwen3.5-0.8B-8bit/runs/gsm8k-math-20261128/`.
The train file SHA-256 is
`40df165d80fec434ee448618b73e69dc7ace3da5360a091fc5b53798866f694a`; the
official test file SHA-256 is
`27ab84c6be7d3c55f4ec3f488ee196f9b9b3c5c7b111ab3d8552fa35ed6410a9`.
Conversion yielded 7,082 train and 391 deterministic validation examples
(selected only from official train by `sha256(question) % 20`). The official
test file contains 1,319 examples; `gsm8k-test-0001` was used in inference
debugging and is excluded, leaving 1,318 untouched evaluation examples.
Source/output files are mode 600 inside mode 700 directories. The conversion
manifest beside the local data records the exclusion and all generated hashes.

`node --test scripts/src/harness-qwen35-math-data.test.mjs` passed 4/4; the
tests cover numeric normalization, deterministic split isolation, exact-test
overlap refusal, and private output permissions. The unchanged base weights
were verified against the pinned SHA before inference. Two initial thinking
mode smoke generations both used all 512 allowed tokens and ended with
`finishReason=length`; neither produced a parseable final numeric answer. One
targeted prompt/sampling adjustment did not resolve the cutoff, so training and
NOMO signed evaluation were stopped before they could contaminate the official
test score. No baseline score or adapter exists for this run. The model and
MLX runtime remain outside the repository; no package was installed in this
session. The pre-existing runtime occupies 1.5 GB, the model 985 MB, this
dataset/run 4.7 MB, and 38 GB remained available at measurement time.

Next: resolve the local Qwen3.5 generation cutoff and verify a clean exact
answer on the train-derived validation set before scoring any official test
examples. Keep the base unchanged and adapters inactive.


2026-11-28: Math worker output limit raised to 2,048 tokens. One train-derived validation prompt measured 48.94 generation tokens/s, 265.95 prompt tokens/s, 42.282 s and 1.002 GB peak MLX allocation. Generation reached the limit without a final answer; training remains blocked. Model configuration lists 262,144 positions; that context length was not tested.

2026-11-28: Math worker limit raised to 8192 and Qwen card presence penalty 1.5 added. Same validation case: thinking 8192 tokens, 163.302 s, 50.47 tokens/s, peak MLX allocation 1.026 GB, truncated without answer. Separate non-thinking diagnostic: 5 tokens, 1.011 s, 52.72 tokens/s, answer 14 instead of 16. One case is not an accuracy benchmark. No training or activation. Model card states 262144 total context tokens; full length was not tested.


## 2026-11-28 G6 8-bit Qwen math speed comparison

Local MLX on 12 deterministic train-derived validation cases, 512-token cap: standard non-thinking 0/12 exact, 1 truncated, 789 ms mean, 84.93 mean per-request tokens/s; concise non-thinking 6/12, 1 truncated, 2960 ms, 72.99 tokens/s; thinking 0/12, 12 truncated, 7215 ms, 72.34 tokens/s. The selected concise non-thinking setting gave 6/24 strict-marker exact on a disjoint validation subset, 2 truncated, mean 2814 ms, 75.79 mean per-request tokens/s. All correct counts also have strict #### marker. Parser checks a marker-only line, not necessarily the last line; raw completions were not retained for re-scoring. Small development subsets are not an official GSM8K score. Reports and scripts are local under the model runs/gsm8k-math-20261128/speed-validation directory. Base 8-bit weight hash unchanged; no install, training, activation or held-out scoring. G5 remains blocked.


## 2026-11-28 G7 Qwen local math through NOMO run-eval

Six public train-derived GSM8K validation prompts ran through isolated Workbench and actual NOMO run-eval using the pinned 8-bit Qwen and a persistent offline MLX worker. Raw completions, references, signed ledger entries, settings, and public key are kept in owner-only local model run folders nomo-eval and nomo-eval-v2. First verifier scored 3/6; inspecting retained outputs exposed a false negative: correct `#### 22` at the end of a sentence was rejected. The local verifier now accepts a final whitespace-delimited marker and still refuses truncation, trailing material, malformed or wrong numeric answers. A second run scored 4/6; all six model responses were byte-identical. Two failures remain wrong answers. Signed corpora sha256:9cc52b08595244d0db9f79b9286f23bc034647512225741f7efdae062da75439 and sha256:64975526d33e404e81f3c824b31f9b5f435e21d221be95e2845d366998ee42e2 were reverified from the 12 retained ledgers and saved keys; those keys need independent pinning for an external trust anchor. Local verifier self-check passed; node --test scripts/src/harness-corpus-freeze.test.mjs scripts/src/harness-qwen35-math-data.test.mjs passed 5/5; git diff --check and work graph check passed. The corpus train/held-out labels are diagnostic partitions of train-derived validation; this small verifier-tuned set is not an unbiased score. No general shared harness or model weights were modified, no RL training or activation occurred. H17 remains blocked on human preference labels.


## 2026-11-28 G8 Local Qwen math adapter and self-service workflow

The Czech guide and offline scripts are under the local 8-bit model directory in `runs/math-pilot-tools`. They cover base inference, supervised QLoRA, standalone adapter inference, paired NOMO scoring and saved evidence verification. A batch of two exhausted the usable memory budget on this 16 GB Mac. Batch one with gradient checkpointing completed 60 steps over a deterministic pool of 1,024 train examples and produced a 3.4 MiB adapter with 62 finite tensors.

On 24 fresh train-derived GSM8K validation cases excluded from optimizer and loss validation data, the base scored 11/24 at 3.27 s and the adapter 4/24 at 1.69 s on average. Two cases improved and nine regressed. The diagnostic provider fixture preserves the actual finish reason for the gate, so truncated outputs score zero. Both corpora and all 52 signed records, including four training probes outside the comparison, were checked from the saved evidence. Five focused tests passed. Results are in `runs/math-lora-pilot-02/comparison.json`. The base is the preferred variant on this sample. G8 verifies supervised fine-tuning and evaluation. Learning from rewards and the independent H17 preferences remain separate work.


## 2026-11-30 G5A GSM8K inference route established

The g5 resume condition is met: a bounded inference route now passes the strict exact verifier on train-derived validation data. The pinned model SHA-256 was re-verified locally before the provenance file was reconstructed (the original run directory had been lost). GSM8K was re-pinned at commit 3101c7d5072418e28b9008a6636bde82a006892c, train sha256 17f347dc…, test sha256 3730d312…; deterministic conversion: 7,090 train / 383 valid / 1,319 held-out, validation modulo method unchanged, disjointness enforced. Conversion tests pass 4/4. All raw data and artifacts stay outside the repository with owner-only permissions.

Worker change: `scripts/src/harness-qwen35-math-inference.py` now accepts optional `thinking` (default true) and `maxTokens` per request; thinking mode and defaults are unchanged.

Three bounded attempts on the same 24 deterministic validation cases, non-thinking, 512-token cap, seed 42:

| route | strict exact | truncated | mean tokens | verdict |
|---|---|---|---|---|
| concise zero-shot | 0/24 | 0 | 5.2 | model answers `# N` directly with no reasoning and no `####` marker |
| fewshot (1 example) | 4/24 | 0 | 85.6 | correct format; arithmetic errors dominate |
| fewshot4 (3 examples) | 6/24 | 0 | 100.2 | best route; errors are arithmetic/reasoning slips |
| fewshot4stop (3 examples + stop instruction) | 3/24 | 0 | 105.3 | regression; model treats "write nothing" as license to stop mid-solution |

Selected route: **fewshot4**, three worked arithmetic examples, non-thinking, temp 0.6, presence penalty 1.5, seed 42, 512-token cap. Zero truncations across all non-thinking attempts; the strict verifier (final marker-only line, nothing trailing) passes. Failures are genuine capability limits of the 0.8B model (multi-step arithmetic slips, hallucinated next-problem continuations), not route failures. Raw completions are retained under `runs/gsm8k-math-20261130/route-baseline/` (owner-only).

This is a validation sample, not an official GSM8K score; the official test split remains untouched. No training ran in this step, base weights unchanged, no adapter activated. Honest expectation: 6/24 is a weak base signal; whether QLoRA can lift it is exactly what a bounded adapter experiment would measure, but G8 already showed the 60-step adapter regressed (4/24) against the base (11/24 on the g8 measurement route), so further training investment needs a clear hypothesis first.

## 2026-11-30 G5B LoRA measurement: format yes, capability no

The bounded adapter measurement is complete. Training: fewshot4-format-matched
GSM8K train data (prompts byte-identical to the inference surface, calculator
annotations stripped, the G8 format lesson applied), LoRA 8 layers, lr 5e-5,
batch 1, grad-accumulation 8, grad-checkpoint, max-seq 1024, seed 42. First run
was externally interrupted around iteration 200; training resumed from the
surviving checkpoint and completed 1000/1000 with saves every 100 iterations.

Strict verifier on the same 24 deterministic validation cases (non-thinking,
512 cap, seed 42):

| variant | strict exact | truncated | mean tokens |
|---|---|---|---|
| base (unchanged) | 6/24 | 0 | 100.2 |
| adapter iter-100 | 2/24 | 0 | 99.4 |
| adapter final | 5/24 | 2 | 120.2 |

Validation loss stayed flat and volatile across the entire run (0.520 → 0.581
→ 0.424 → 0.518) while train loss halved, memorizing solutions without
generalizable reasoning. Per-case, the final adapter gains 4 cases the base
misses but loses 5 the base answers: churn, not improvement. Adapter outputs
end with `#### N` consistently, the format surface trained perfectly; the
regression is arithmetic correctness on multi-step problems.

**Verdict: all adapters remain INACTIVE. The unchanged base fewshot4 route is
the inference path.** Format-matching training data is necessary but not
sufficient: a 0.8B model does not buy multi-step arithmetic reliability from
LoRA at this scale. The next hypothesis needs a different lever, a larger
local model, tool-use arithmetic, or verifier-in-the-loop, not more
iterations of the same recipe.
