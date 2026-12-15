local base = 0x10A000

local function by_ext(name)
  local rest = name
  while true do
    local dot = rest:find('.', 1, true)
    if not dot then
      return
    end
    rest = rest:sub(dot + 1)
    if T.ext[rest] then
      return T.ext[rest]
    end
  end
end

local function file_icon(name)
  local tail = vim.fs.basename(name)
  local i = T.file[tail] or by_ext(tail)
  if i then
    return i
  end
  local ft = vim.filetype.match { filename = tail }
  return ft and T.ft[ft]
end

local function lookup(category, name)
  name = name:lower()
  if category == 'directory' then
    return T.dir[vim.fs.basename(name)] or T.default_dir
  elseif category == 'file' then
    return file_icon(name) or T.default_file
  elseif category == 'extension' then
    return T.ext[name] or by_ext(name)
  elseif category == 'filetype' then
    return T.ft[name]
  end
end

local function patch(m)
  local get = m.get
  m.get = function(category, name)
    local icon, hl, is_default = get(category, name)
    local ok, i = pcall(lookup, category, name)
    if ok and i then
      return vim.fn.nr2char(base + i), hl, false
    end
    return icon, hl, is_default
  end
end

local function patch_snacks(m)
  local file = m.file
  m.file = function(item, picker)
    if item.dir and item.open then
      item = setmetatable({ open = false }, { __index = item })
    end
    return file(item, picker)
  end
end

local function by_name(name, ext)
  local i
  if type(name) == 'string' and name ~= '' then
    i = file_icon(name:lower())
  end
  if not i and type(ext) == 'string' and ext ~= '' then
    i = by_ext('.' .. ext:lower())
  end
  return i
end

local function by_ft(ft)
  return type(ft) == 'string' and T.ft[ft:lower()] or nil
end

local function patch_devicons(m)
  local function wrap(name, find)
    local get = m[name]
    if type(get) ~= 'function' then
      return
    end
    m[name] = function(a, b, ...)
      local icon, x, y = get(a, b, ...)
      local ok, i = pcall(find, a, b)
      if ok and not i and icon then
        i = T.default_file
      end
      if ok and i then
        return vim.fn.nr2char(base + i), x, y
      end
      return icon, x, y
    end
  end
  for _, name in ipairs { 'get_icon', 'get_icon_color', 'get_icon_colors', 'get_icon_cterm_color' } do
    wrap(name, by_name)
    wrap(name .. '_by_filetype', by_ft)
  end
end

local function find(name)
  for _, loader in ipairs(package.loaders) do
    local f = loader(name)
    if type(f) == 'function' then
      return f
    end
  end
end

local function hook(name, fn)
  local m = package.loaded[name]
  if m then
    if type(m) == 'table' then
      fn(m)
    end
    return
  end
  local prev = package.preload[name]
  local function load(...)
    package.preload[name] = prev
    local f = find(name)
    if not f then
      package.preload[name] = load
      package.loaded[name] = nil
      error(("module '%s' not found"):format(name), 0)
    end
    local mod = f(...)
    if type(mod) == 'table' then
      fn(mod)
    end
    return mod
  end
  package.preload[name] = load
end

hook('mini.icons', patch)
hook('nvim-web-devicons', patch_devicons)
hook('snacks.picker.format', patch_snacks)
