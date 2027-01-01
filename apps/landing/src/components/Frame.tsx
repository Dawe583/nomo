import type { ReactNode } from "react";

/** One window chrome for every terminal and screenshot on the page. */
export function Window({ title, meta, status, children, className = "" }: { title: ReactNode; meta?: ReactNode; status?: ReactNode; children: ReactNode; className?: string }) {
  return (
    <div className={`window overflow-hidden rounded-lg border border-white/10 bg-[#0c0e10] text-neutral-200 ${className}`}>
      <div className="flex h-11 items-center justify-between gap-3 border-b border-white/10 bg-white/[0.025] px-4 font-mono text-xs text-neutral-400">
        <span className="flex min-w-0 items-center gap-3">
          <span className="grid grid-cols-2 gap-0.5" aria-hidden="true"><i className="size-1.5 bg-[#ff705e]" /><i className="size-1.5 bg-white/20" /><i className="size-1.5 bg-white/20" /><i className="size-1.5 bg-white/20" /></span>
          <span className="truncate">{title}</span>
        </span>
        {meta && <span className="flex shrink-0 items-center gap-3">{meta}</span>}
      </div>
      {children}
      {status && <div className="flex items-center justify-between gap-3 border-t border-white/10 bg-white/[0.025] px-4 py-2 font-mono text-xs text-neutral-500 sm:text-[11px]">{status}</div>}
    </div>
  );
}

const TOKEN = /("[^"]*"|'[^']*'|https?:\/\/\S+|--?[a-zA-Z][\w-]*|\$[A-Z_]+|&&|\b(?:git|cd|pnpm|node|bash|DELETE|FROM|WHERE|IN)\b|\b\d+\b)/g;
const tone = (t: string) =>
  /^["']/.test(t) ? "text-[#8fd9a8]" : /^http/.test(t) ? "text-[#8ab4ff]" : /^-|^\$|^&/.test(t) ? "text-[#4cc3d9]" : /^\d/.test(t) ? "text-[#f2b880]" : "text-[#ff8a7a]";

export function Code({ code, prompt }: { code: string; prompt?: boolean }) {
  return (
    <pre className="overflow-x-auto py-4 font-mono text-[12px] leading-7 sm:text-[13px]">
      {code.split("\n").map((line, n) => (
        <div key={n} className="flex px-4 hover:bg-white/[0.04]">
          <span className="w-7 shrink-0 select-none text-neutral-600">{prompt ? "$" : n + 1}</span>
          <code className="min-w-0 whitespace-pre pr-4 max-sm:whitespace-pre-wrap max-sm:pr-0 max-sm:[overflow-wrap:anywhere]">{line.split(TOKEN).map((part, k) => (k % 2 ? <span key={k} className={tone(part)}>{part}</span> : part))}</code>
        </div>
      ))}
    </pre>
  );
}
