import { readLedgerFeed, watchLedgerFeed, type FeedPage, type LedgerFeedWatch } from "../../ledger/src/feed.ts";
import { homedir } from "node:os";
import { join } from "node:path";
import { dataDir } from "../../ledger/src/paths.ts";

export type FeedCommandIo = {
  readonly stdout: (line: string) => void;
  readonly stderr: (line: string) => void;
  readonly env?: Readonly<NodeJS.ProcessEnv>;
};

export type FeedCommandOptions = {
  readonly readFeed?: typeof readLedgerFeed;
  readonly watchFeed?: typeof watchLedgerFeed;
};

export async function runFeedCommand(
  argv: readonly string[],
  io: FeedCommandIo,
  options: FeedCommandOptions = {},
): Promise<number> {
  const readFeed = options.readFeed ?? readLedgerFeed;
  const watchFeed = options.watchFeed ?? watchLedgerFeed;
  try {
    const parsed = parseFeedArgs(argv, io.env ?? process.env);
    const page = await readFeed(parsed.ledger);
    let lastPrinted = printPage(page, parsed.json, io.stdout, 0, parsed.follow);
    if (!parsed.follow) return 0;
    // Every read failure prints once per distinct message: a broken ledger
    // must announce itself instead of letting the frozen view read as live,
    // but a file mid-rotation must not spam the terminal on every poll.
    let lastErrorText = "";
    activeWatch = watchFeed(parsed.ledger, (next) => {
      lastPrinted = printPage(next, parsed.json, io.stdout, lastPrinted, true);
    }, {
      onError: (error) => {
        const text = error instanceof Error ? error.message : String(error);
        if (text === lastErrorText) return;
        lastErrorText = text;
        io.stderr(`nomo feed: ledger read failed: ${text}`);
      },
    });
    return 0;
  } catch (error) {
    io.stderr(`nomo feed failed: ${error instanceof Error ? error.message : String(error)}`);
    return 1;
  }
}

let activeWatch: LedgerFeedWatch | null = null;

export function closeActiveFeedWatch(): void {
  activeWatch?.close();
  activeWatch = null;
}

type FeedArgs = {
  readonly ledger: string;
  readonly follow: boolean;
  readonly json: boolean;
};

function parseFeedArgs(argv: readonly string[], env: Readonly<NodeJS.ProcessEnv>): FeedArgs {
  let ledger: string | undefined;
  let follow = false;
  let json = false;
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index]!;
    if (arg === "--ledger") {
      ledger = argv[index + 1];
      if (ledger === undefined || ledger === "") throw new Error("--ledger needs a path");
      index += 1;
    } else if (arg === "--follow") {
      follow = true;
    } else if (arg === "--json") {
      json = true;
    } else {
      throw new Error(`unknown feed option ${JSON.stringify(arg)}`);
    }
  }
  return { ledger: ledger ?? defaultLedgerPath(env), follow, json };
}

function defaultLedgerPath(env: Readonly<NodeJS.ProcessEnv>): string {
  const dir = env.NOMO_LEDGER_DIR ?? join(dataDir(homedir()), "ledger");
  const workspace = env.NOMO_WORKSPACE ?? "default";
  return join(dir, `${workspace}.jsonl`);
}

function printPage(
  page: FeedPage,
  json: boolean,
  stdout: (line: string) => void,
  afterSeq: number,
  follow: boolean,
): number {
  const records = page.records.filter((record) => record.seq > afterSeq);
  if (json) {
    if (follow) {
      for (const record of records) stdout(JSON.stringify(record));
    } else {
      stdout(JSON.stringify({ ...page, records }));
    }
  } else {
    if (!follow || afterSeq === 0) {
      stdout(
        `integrity: hash chain verified; signatures ${
          page.signed ? "checked" : "not checked"
        }`,
      );
      stdout("seq at tool klass decision argsDigest rule policyDigest rationale digest");
    }
    for (const record of records) {
      // "-" is the honest rendering of both kinds of absence: a record with no
      // attribution and a record whose decision named no rule. Printing an
      // empty column for either would make them look like the same record.
      stdout([
        record.seq,
        record.at,
        record.tool,
        record.klass,
        record.decision,
        record.argsDigest,
        record.attribution?.rule?.index ?? "-",
        record.attribution?.policyDigest ?? "-",
        record.attribution?.rule?.rationale === undefined
          ? "-"
          : record.attribution.rule.rationale,
        record.digest,
      ].join(" "));
    }
  }
  return records.length === 0 ? afterSeq : records[records.length - 1]!.seq;
}
