# NOMO Studio

Open a confirmed Git project with `nomo tui --project .` and request a change.
Studio uses a local `nvim` executable on PATH and a controlling Unix terminal.
The normal review and approval flow also works without Neovim.

## Edit before approval

| Where | Key | Action |
| --- | --- | --- |
| AI project diff | E | Open editable drafts, one tab per file |
| AI project diff | D | Compare each original with its editable draft |
| Diff editor | T | Toggle the first AI proposal as a third pane |
| Editor | gt / gT | Next or previous file |
| Diff editor | ]c / [c | Next or previous change |
| Editor, Visual mode | Space a | Save drafts and attach selected lines to review, up to 4096 bytes |
| Editor, Normal mode | F5 or :wqa | Save and return to review |
| Editor, Normal mode | F6 or :cq | Cancel the editor session |
| Review | c | Bring the diff and selected lines to the composer for a follow-up |
| Studio review | A then Y | Confirm all remaining edits as a single batch |

Review the entire new diff before confirming. Reopening Studio invalidates the
old approval. Editing uses temporary files, and saving in Neovim does not write
to the checkout. Files reverted to the original drop out of the batch.
The composer does not automatically submit selected code. Inspect the prompt
before sending it to a model.

## History

Open `/timeline` in the project session. Choose an applied or recovered
batch and press **D** for before/after or **E** for the applied version.
Use **q** to close. **U** in Timeline starts a separate reviewed undo.
New batches store verified postimages in the private project backup area.
Older events require the applied file to still match its recorded digest.
Numbered `/changes` entries open as read-only comparisons.

**G** in Timeline opens the last ten local Git commits in tabs. Patches are
limited to approved manifest paths. Merge commits and oversized patches may
have no preview. This view cannot rewrite commits.

## Profile and limits

NOMO starts an external editor with its own Lua profile, temporary home,
no personal plugins, no modelines, no swap and no persistent undo. Diff panes
stack when opened below 88 columns. Files must be UTF-8 text up to 2 MiB.
The regular project diff limits still apply. Edited drafts remain in the
current review until applied or dismissed. Closing NOMO can lose unsaved work.
A crashed editor may leave private temporary files. Review any recovery path
reported by NOMO. Neovim runs as the local user and is not an OS sandbox.

## Optional launcher for personal Neovim or AstroNvim

Add `integrations/nomo.nvim` to the runtime path before plugin loading or source
its `plugin/nomo.lua` explicitly. Run `:NomoChat` in a Git project, or select
lines and run `:'<,'>NomoAsk`. Confirm project access, then press Alt-p in
the NOMO composer to paste the selection. This launcher requires `nomo` on PATH
and a Neovim version with terminal jobstart support. It installs no keybindings
outside the new terminal buffer.

## Long patches

Use F4 in Studio to toggle visual wrapping across the current tab. This leaves
the file contents unchanged.

In the Rust TUI, open Local Git from the workspace explorer and press P to
fetch the latest 30 pull requests using an authenticated GitHub CLI. Select a
GitHub row and press D. In a document diff, press F to read the full patch.
Use j/k, Page Up/Down and Home/End to navigate. Esc returns to the list.
The counter tracks screen rows after wrapping. Document versions are limited
to 256,000 UTF-16 code units each. GitHub may reject oversized patches.
