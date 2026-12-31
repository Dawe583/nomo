import type { Icon } from "@phosphor-icons/react";
import { Reveal } from "./fx";

/** One heading block for every section: a small labelled icon, the title and one line under it. */
export function Heading({ icon: I, label, title, sub, className = "" }: { icon: Icon; label: string; title: string; sub?: string; className?: string }) {
  return (
    <div className={className}>
      <Reveal>
        <p className="mb-5 flex items-center gap-3 font-mono text-xs uppercase tracking-[0.18em] text-muted-foreground">
          <I size={18} weight="duotone" className="text-primary" />
          {label}
          <span className="h-px w-10 bg-border" />
        </p>
        <h2 className="display max-w-3xl text-4xl sm:text-6xl">{title}</h2>
      </Reveal>
      {sub && <p className="mt-5 max-w-xl text-muted-foreground">{sub}</p>}
    </div>
  );
}
