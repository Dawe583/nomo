import { Brain } from "@phosphor-icons/react";
import { LEARNING_COPY } from "@/content/landingContent";
import { Reveal } from "./fx";
import { Heading } from "./Heading";
import { Window } from "./Frame";

export function Learning() {
  return (
    <section id="learning" className="border-t border-border py-16 sm:py-32">
      <div className="wrap grid grid-cols-1 items-center gap-10 lg:grid-cols-2">
        <Heading icon={Brain} label={LEARNING_COPY.eyebrow} title={LEARNING_COPY.title} sub={LEARNING_COPY.subtitle} />
        <Reveal delay={0.1} className="min-w-0">
          <Window title="nomo tui / harness">
            <pre className="overflow-x-auto py-4 font-mono text-[12px] leading-7 sm:text-[13px]">
              {LEARNING_COPY.commands.map((command) => (
                <div key={command} className="flex px-4 hover:bg-white/[0.04]">
                  <span className="w-7 shrink-0 select-none text-neutral-600" aria-hidden="true">&gt;</span>
                  <code className="min-w-0 whitespace-pre pr-4 max-sm:whitespace-pre-wrap max-sm:[overflow-wrap:anywhere]">{command}</code>
                </div>
              ))}
            </pre>
          </Window>
        </Reveal>
      </div>
    </section>
  );
}
