-- Optional launcher for a personal Neovim profile. Never submits a prompt.
if vim.g.loaded_nomo then return end
vim.g.loaded_nomo = true

local function launch(opts)
  local root = vim.fs.root(0, '.git') or vim.fs.root(vim.fn.getcwd(), '.git')
  if not root then return vim.notify('Open a Git project first', vim.log.levels.WARN) end
  local prompt
  if opts.range > 0 then
    local text = table.concat(vim.api.nvim_buf_get_lines(0, opts.line1 - 1, opts.line2, false), '\n')
    if #text > 4096 or text:find('[%z\1-\8\11-\31\127]') then
      return vim.notify('Select up to 4096 bytes of plain text', vim.log.levels.WARN)
    end
    prompt = ('Review %s lines %d-%d\n%s\nRequested change: '):format(
      vim.fn.expand('%:t'):gsub('%c', '?'), opts.line1, opts.line2, text)
  end
  local cmd = vim.deepcopy(vim.g.nomo_command or {'nomo', 'tui'})
  vim.list_extend(cmd, {'--project', root})
  vim.cmd('tabnew')
  local job = vim.fn.jobstart(cmd, {term = true, cwd = root})
  if job <= 0 then return vim.notify('Could not launch nomo tui', vim.log.levels.ERROR) end
  if prompt then
    vim.keymap.set('t', '<M-p>', function()
      if not prompt then return end
      vim.api.nvim_chan_send(job, '\027[200~' .. prompt .. '\027[201~')
      prompt = nil
    end, {buffer=true, desc='Paste selected lines into NOMO without sending'})
  end
  vim.cmd('startinsert')
end

vim.api.nvim_create_user_command('NomoChat', launch, {desc='Open NOMO for the current project'})
vim.api.nvim_create_user_command('NomoAsk', launch, {range=true, desc='Stage selected lines, then Alt-p in the NOMO composer'})
