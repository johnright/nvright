local chan = ...

vim.api.nvim_create_user_command('NvrightShot', function(o)
  local win = vim.api.nvim_get_current_win()
  local info = vim.fn.getwininfo(win)[1]
  local first, last = math.max(o.line1, info.topline), math.min(o.line2, info.botline)
  if first > last then
    return vim.notify('NvrightShot: those lines are not on screen', vim.log.levels.WARN)
  end
  local top = vim.fn.screenpos(win, first, 1).row
  local height = vim.api.nvim_win_text_height(win, { start_row = first - 1, end_row = last - 1 }).all
  height = math.min(height, info.winrow + info.height - top)
  local longest = 0
  for _, line in ipairs(vim.api.nvim_buf_get_lines(0, first - 1, last, false)) do
    longest = math.max(longest, vim.fn.strdisplaywidth(line))
  end
  local leftcol = vim.fn.winsaveview().leftcol
  local width = math.min(info.width, info.textoff + math.max(longest - leftcol, 0) + 2)
  if top < 1 or height < 1 then
    return
  end
  vim.cmd.redraw()
  pcall(vim.rpcnotify, chan, 'nvright_shot', top - 1, info.wincol - 1, height, width, o.args, last - first + 1)
end, { range = true, nargs = '?', complete = 'file', desc = 'Copy the lines as an image, or save it to a file' })
