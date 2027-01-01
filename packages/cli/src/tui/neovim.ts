import { spawn } from "node:child_process";
import { constants } from "node:fs";
import { mkdtemp, open, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { shareRedactSecrets } from "../../../workbench/src/share-redaction.ts";
import type { ProjectEditor } from "../../../workbench/src/project-editor.ts";

// Only fixed, generated names enter Ex commands. Project labels are data.
const profile = String.raw`
vim.g.mapleader=' '
vim.o.modeline=false
vim.o.exrc=false
vim.o.swapfile=false
vim.o.undofile=false
vim.o.writebackup=false
vim.o.backup=false
vim.o.hidden=true
vim.o.laststatus=3
vim.o.showtabline=2
vim.o.termguicolors=vim.env.TERM_PROGRAM~='Apple_Terminal'
vim.o.diffopt='internal,filler,closeoff,algorithm:histogram,indent-heuristic,linematch:60'
vim.o.splitright=true
vim.o.mouse='a'
vim.o.showmode=true
vim.cmd('syntax enable')
local spec=vim.json.decode(table.concat(vim.fn.readfile('review.json')))
local function paint(name,fg,bg,c,b)
  vim.api.nvim_set_hl(0,name,{fg=fg,bg=bg,ctermfg=c,ctermbg=b})
end
paint('Normal','#e0e5f2','#101119',254,233)
paint('LineNr','#848aa8','#101119',103,233)
paint('CursorLineNr','#c0b9ff','#1d2032',147,235)
paint('StatusLine','#e2dfff','#30304b',189,237)
paint('TabLineSel','#101119','#b9acff',233,147)
paint('DiffAdd','#9cf3cd','#11362f',121,22)
paint('DiffDelete','#ffacb7','#41212e',217,52)
paint('DiffChange','#cfd6ff','#252949',189,17)
paint('DiffText','#fff2ab','#524535',229,58)
paint('NomoBase','#9fb3d5','#202941',146,235)
paint('NomoDraft','#092621','#79ebc8',16,115)
paint('NomoAI','#201634','#c7adff',17,183)
paint('NomoBrand','#081721','#70f4ff',17,123)
paint('Search','#101119','#ffc281',233,215)
paint('IncSearch','#101119','#70f4ff',233,123)
paint('NomoDim','#97a2bd','#191d2c',146,235)
paint('NomoFocus','#f1f3ff','#344061',255,60)
paint('NomoHot','#ffc281','#191d2c',215,235)
paint('CursorLine','#e2e8ff','#1c2335',255,235)
paint('WinSeparator','#53658b','#101119',60,233)
paint('Folded','#8fa4cd','#171c29',109,234)
paint('Visual','#f4f6ff','#39486f',255,60)
paint('WinBar','#c5cce2','#191d2c',252,235)
paint('WinBarNC','#929cb6','#191d2c',146,235)
vim.opt.fillchars={diff=' ',fold=' ',eob=' ',vert='│'}
vim.o.showmode=false
vim.o.splitbelow=true
vim.o.scrolloff=4
vim.o.foldcolumn='0'
local function escape(s) return (s:gsub('%%','%%%%')) end
local function ellipsis(s,width)
  if vim.fn.strdisplaywidth(s)<=width then return s end
  local tail=vim.fn.strcharpart(s,math.max(0,vim.fn.strchars(s)-width+1))
  while vim.fn.strdisplaywidth(tail)>width-1 do tail=vim.fn.strcharpart(tail,1) end
  return '…'..tail
end
function _G.NomoTabs()
  local pos=vim.fn.tabpagenr()
  local n=#spec.files
  local cols=vim.o.columns
  local width=math.max(1,math.min(24,math.floor((cols-24)/n)-6))
  local compact=width<7
  local s='%#NomoBrand# ◆ NOMO %#NomoDim# '
  for i,f in ipairs(spec.files) do
    if not compact or i==pos then
      local label=ellipsis(vim.fn.fnamemodify(f.label,':t'),compact and math.max(1,cols-26) or width)
      local changed=f.buf and vim.api.nvim_buf_is_valid(f.buf) and vim.bo[f.buf].modified
      s=s..'%'..i..'T'..(i==pos and '%#NomoFocus#' or '%#NomoDim#')..' '..i..' '..escape(label)..(changed and ' ● ' or '   ')..'%T'
    end
  end
  return s..'%#NomoDim#%='..pos..' / '..n..'  '
end
function _G.NomoStatus()
  local w=vim.o.columns
  local mode=({n='NORMAL',i='INSERT',v='VISUAL',V='LINES',c='COMMAND',R='REPLACE'})[vim.fn.mode()] or 'EDIT'
  local left=spec.history and '%#NomoBase# ◇ HISTORY ' or '%#NomoDraft# ◆ '..mode..' '
  local keys=spec.history and 'q Close' or 'F5 Review  F6 Cancel'
  if w>118 then keys='F4 Wrap  '..keys end
  if w>62 then keys='gt Files  '..keys end
  if w>80 and spec.diff then keys='[c ]c Changes  '..keys end
  if w>105 and not spec.history then keys=(spec.diff and 'T AI  ' or '')..'Space+a Ask  '..keys end
  if w<44 then keys=spec.history and 'q' or 'F5 / F6' end
  return left..'%#NomoDim#  %l:%c %='..keys..'  %#NomoFocus# %p%% '
end
vim.o.tabline='%!v:lua.NomoTabs()'
vim.o.statusline='%!v:lua.NomoStatus()'
local function panel(file,locked,label)
  vim.cmd('edit '..file)
  vim.bo.readonly=locked
  vim.bo.modifiable=not locked
  vim.bo.fixendofline=false
  vim.wo.number=true
  vim.wo.cursorline=true
  vim.wo.wrap=false
  vim.wo.breakindent=true
  local f=spec.files[vim.fn.tabpagenr()]
  local role=label=='AI PROPOSAL' and 'NomoAI' or locked and 'NomoBase' or 'NomoDraft'
  vim.wo.winbar='%#'..role..'# '..(locked and '◇ ' or '◆ ')..label..' %*  %<'..escape(f.label)..'%=%m '
  if file==f.draft then f.buf=vim.api.nvim_get_current_buf() end
  if spec.diff then vim.cmd('diffthis') end
end
for i,f in ipairs(spec.files) do
  if i>1 then vim.cmd('tabnew') end
  if spec.diff then
    panel(f.base,true,spec.history and 'BEFORE' or 'ORIGINAL')
    vim.cmd(vim.o.columns<88 and 'new' or 'vnew')
  end
  panel(f.draft,spec.history,spec.history and (f.draft:match('%.diff$') and 'COMMIT' or 'APPLIED') or 'DRAFT')
  if spec.diff then
    vim.cmd('normal! gg')
    if vim.fn.diff_hlID(1,1)==0 then vim.cmd('silent! normal! ]c') end
  end
end
vim.cmd('tabfirst')
if not spec.history then
  vim.keymap.set('x','<leader>a',function()
    local a,b=vim.fn.line('v'),vim.fn.line('.')
    if a>b then a,b=b,a end
    local text=table.concat(vim.api.nvim_buf_get_lines(0,a-1,b,false),'\n')
    if #text>4096 then print('Select up to 4096 bytes') return end
    vim.fn.writefile({vim.json.encode({text=spec.files[vim.fn.tabpagenr()].label..' '..a..'-'..b..'\n'..text})},'selection.json')
    vim.cmd('wall')
    vim.cmd('qa')
  end)
  if spec.diff then
    vim.keymap.set('n','T',function()
      if vim.t.ai and vim.api.nvim_win_is_valid(vim.t.ai) then
        vim.api.nvim_win_close(vim.t.ai,true)
        return
      end
      local active=vim.api.nvim_get_current_win()
      vim.cmd('1wincmd w')
      vim.cmd(vim.o.columns<110 and 'new' or 'vnew')
      vim.t.ai=vim.api.nvim_get_current_win()
      panel(spec.files[vim.fn.tabpagenr()].ai,true,'AI PROPOSAL')
      vim.api.nvim_set_current_win(active)
      vim.cmd('wincmd =')
    end)
  end
end
vim.keymap.set('n','<F4>',function()
  local wrap=not vim.wo.wrap
  for _,win in ipairs(vim.api.nvim_tabpage_list_wins(0)) do
    vim.wo[win].wrap=wrap
  end
end)
vim.keymap.set('n','<F5>',spec.history and '<cmd>qa!<CR>' or '<cmd>wall<CR><cmd>qa<CR>')
vim.keymap.set('n','<F6>','<cmd>cq<CR>')
if spec.history then vim.keymap.set('n','q','<cmd>qa!<CR>') end
`;

export const openNeovim: ProjectEditor = async (files, mode, history) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-studio-"));
  let retain = false;
  try {
    const names = [];
    for (const [i, file] of files.entries()) {
      for (const bytes of [file.base, file.draft]) {
        if (bytes.length > 2097152 || bytes.includes(0))
          throw new Error("Studio supports text up to 2 MiB per file.");
        new TextDecoder("utf8", { fatal: true }).decode(bytes);
      }
      const name =
        i +
        1 +
        "-" +
        basename(file.path)
          .replace(/[^a-zA-Z0-9._-]/g, "_")
          .slice(-100);
      const base = "original-" + name,
        draft = "draft-" + name;
      await writeFile(join(dir, base), file.base, { mode: 0o400 });
      await writeFile(join(dir, draft), file.draft, {
        mode: history ? 0o400 : 0o600,
      });
      const ai = "ai-" + name;
      if (!history && mode === "diff")
        await writeFile(join(dir, ai), file.ai ?? file.draft, { mode: 0o400 });
      names.push({
        base,
        draft,
        ai,
        label: file.path.replace(
          /[\x00-\x1f\x7f-\x9f\u202a-\u202e\u2066-\u2069]/g,
          "?",
        ),
      });
    }
    await writeFile(
      join(dir, "review.json"),
      JSON.stringify({ files: names, diff: mode === "diff", history }),
    );
    await writeFile(join(dir, "studio.lua"), profile);
    const tty = await open("/dev/tty", "r+");
    try {
      const code = await new Promise<number | null>((resolve, reject) => {
        const child = spawn(
          "nvim",
          ["-u", "NONE", "-i", "NONE", "-n", "--noplugin", "-S", "studio.lua"],
          {
            cwd: dir,
            stdio: [tty.fd, tty.fd, tty.fd],
            env: {
              HOME: dir,
              PATH: process.env.PATH,
              TERM: process.env.TERM,
              TERM_PROGRAM: process.env.TERM_PROGRAM,
              COLORTERM: process.env.COLORTERM,
              LANG: "en_US.UTF-8",
              XDG_CONFIG_HOME: dir,
              XDG_DATA_HOME: dir,
              XDG_STATE_HOME: dir,
              XDG_CACHE_HOME: dir,
            },
          },
        );
        child.once("error", () =>
          reject(new Error("Cannot start Neovim. Check nvim on PATH.")),
        );
        child.once("exit", resolve);
      });
      if (code === 1) throw new Error("Neovim cancelled.");
      retain = !history;
      if (code !== 0) throw new Error("Neovim stopped unexpectedly.");
    } finally {
      await tty.close();
    }
    const drafts = [];
    if (!history)
      for (const { draft } of names) {
        const f = await open(
          join(dir, draft),
          constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK,
        );
        try {
          const stat = await f.stat();
          if (!stat.isFile() || stat.nlink !== 1 || stat.size > 2097152)
            throw new Error("Invalid draft file.");
          drafts.push(await f.readFile());
        } finally {
          await f.close();
        }
      }
    let selection: string | undefined;
    if (!history) {
      const f = await open(
        join(dir, "selection.json"),
        constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK,
      ).catch((error) => {
        if (error.code !== "ENOENT") throw error;
      });
      if (f)
        try {
          const stat = await f.stat();
          if (!stat.isFile() || stat.nlink !== 1 || stat.size > 32768)
            throw new Error("Invalid selection.");
          const { text } = JSON.parse(await f.readFile("utf8"));
          if (typeof text === "string" && text.length <= 5000)
            selection = shareRedactSecrets(text);
        } finally {
          await f.close();
        }
    }
    retain = false;
    return { drafts, ...(selection ? { selection } : {}) };
  } catch (error) {
    if (retain) throw new Error("Check saved drafts in " + dir);
    throw error;
  } finally {
    if (!retain) await rm(dir, { recursive: true, force: true });
  }
};
