import { Command } from "cmdk";
import { SITE_LINKS } from "@/content/landingContent";
import { jump } from "./Chrome";
import { copyText, SIM_COMMAND } from "./Rest";

type Props = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  sections: readonly (readonly [string, string])[];
  run: (action: () => void) => void;
  toggle: () => void;
};

export default function CommandMenu({ open, onOpenChange, sections, run, toggle }: Props) {
  return (
    <Command.Dialog open={open} onOpenChange={onOpenChange} label="Command menu">
      <div className="overflow-hidden rounded-lg border border-border bg-card shadow-2xl">
        <Command.Input placeholder="Jump to a section or run an action" className="w-full border-b border-border bg-transparent px-4 py-4 outline-none" />
        <Command.List className="max-h-72 overflow-auto p-2 text-sm text-muted-foreground">
          <Command.Empty className="p-4">No match.</Command.Empty>
          {sections.map(([id, l]) => <Command.Item key={id} onSelect={() => run(() => jump(id))} className="cursor-pointer rounded-lg px-3 py-2.5">{l}</Command.Item>)}
          <Command.Item onSelect={() => run(() => copyText(SIM_COMMAND))} className="cursor-pointer rounded-lg px-3 py-2.5">Copy simulation commands</Command.Item>
          <Command.Item onSelect={() => run(toggle)} className="cursor-pointer rounded-lg px-3 py-2.5">Switch theme</Command.Item>
          <Command.Item onSelect={() => run(() => { location.href = SITE_LINKS.github; })} className="cursor-pointer rounded-lg px-3 py-2.5">Open GitHub</Command.Item>
        </Command.List>
      </div>
    </Command.Dialog>
  );
}
