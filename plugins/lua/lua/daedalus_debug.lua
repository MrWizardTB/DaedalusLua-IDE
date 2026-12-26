-- Daedalus Lua's debugger: runs a Lua program under a line hook, in any Lua from 5.1 to
-- 5.5 and LuaJIT, with nothing to install.
--   lua daedalus_debug.lua PROGRAM.lua ARGS…
-- DAEDALUS_DEBUG_DIR holds two named pipes made by the IDE: `events`, where this writes
-- one JSON object per line, and `commands`, where the IDE writes one Lua table per line.
-- Every command is followed by {cmd="batch_end"}, and the file `poke` there holds how
-- many commands were sent: a running program looks at it every thousand lines, so it
-- reads commands (pause, breakpoints) without waiting on the pipe.

local DIR = assert(os.getenv("DAEDALUS_DEBUG_DIR"), "DAEDALUS_DEBUG_DIR is not set")
local CWD = (os.getenv("DAEDALUS_DEBUG_CWD") or os.getenv("PWD") or "."):gsub("\\", "/")

-- LuaJIT runs compiled code without calling the hook: it is turned off.
if type(jit) == "table" and jit.off then jit.off() end

local getinfo, getlocal, getupvalue, sethook = debug.getinfo, debug.getlocal, debug.getupvalue, debug.sethook
local unpack = table.unpack or unpack
local pack = table.pack or function(...) return { n = select("#", ...), ... } end
local SELF = getinfo(1, "S").source

---------------------------------------------------------------------------- JSON out

local function quote(s)
  s = s:gsub('[%c"\\]', function(c)
    if c == '"' then return '\\"' end
    if c == "\\" then return "\\\\" end
    if c == "\n" then return "\\n" end
    if c == "\t" then return "\\t" end
    if c == "\r" then return "\\r" end
    return string.format("\\u%04x", c:byte())
  end)
  return '"' .. s .. '"'
end

local encode
local function encode_list(v)
  local out = {}
  for i = 1, #v do out[i] = encode(v[i]) end
  return "[" .. table.concat(out, ",") .. "]"
end
encode = function(v)
  local t = type(v)
  if t == "table" then
    if v[1] ~= nil or v.__list then return encode_list(v) end
    local out = {}
    for k, x in pairs(v) do
      if k ~= "__list" then out[#out + 1] = quote(tostring(k)) .. ":" .. encode(x) end
    end
    return "{" .. table.concat(out, ",") .. "}"
  elseif t == "number" then
    return string.format("%.17g", v)
  elseif t == "boolean" then
    return tostring(v)
  elseif v == nil then
    return "null"
  end
  return quote(tostring(v))
end

local function list(t) t.__list = true; return t end

------------------------------------------------------------------------------ pipes

local out = assert(io.open(DIR .. "/events", "w"))
local inp = assert(io.open(DIR .. "/commands", "r"))

local function send(t)
  out:write(encode(t), "\n")
  out:flush()
end

local function compile(src, env, name)
  if setfenv and loadstring then
    local f, e = loadstring(src, name)
    if f then setfenv(f, env) end
    return f, e
  end
  return load(src, name, "t", env)
end

local batches_read = 0

-- The next command; the program ends when the IDE has gone.
local function receive()
  local line = inp:read("*l")
  if not line then os.exit(1) end
  local f = compile("return " .. line, {}, "=command")
  local ok, c = pcall(f or error)
  if not ok or type(c) ~= "table" then return { cmd = "?" } end
  if c.cmd == "batch_end" then batches_read = batches_read + 1 end
  return c
end

---------------------------------------------------------------------------- places

local seen = {}
-- A chunk's source ("@./src/cart.lua") as the whole path the IDE has, or false.
local function path_of(source)
  local p = seen[source]
  if p ~= nil then return p end
  p = false
  if source:sub(1, 1) == "@" then
    p = source:sub(2):gsub("\\", "/")
    if p:sub(1, 2) == "./" then p = p:sub(3) end
    if p:sub(1, 1) ~= "/" and not p:match("^%a:/") then p = CWD .. "/" .. p end
    p = p:gsub("/%./", "/")
    repeat
      local before = p
      p = p:gsub("/[^/]+/%.%./", "/", 1)
    until p == before
  end
  seen[source] = p
  return p
end

----------------------------------------------------------------------------- state

local breakpoints = {} -- [path] = { [line] = condition or true }
local mode = "run" -- run, pause, into, over, out
local step_depth, step_thread = 0, nil
local hook -- below

local function set_breakpoints(all)
  breakpoints = {}
  for _, b in ipairs(all or {}) do
    local per = breakpoints[b.file] or {}
    breakpoints[b.file] = per
    per[b.line] = (b.cond and b.cond ~= "") and b.cond or true
  end
end

-- How deep the stack is, from the hook: our own frames are left out.
local function depth()
  local d, level = 0, 3
  while true do
    local info = getinfo(level, "S")
    if not info then return d end
    if info.source ~= SELF then d = d + 1 end
    level = level + 1
  end
end

----------------------------------------------------------------------- values

local refs, next_ref = {}, 0
local function new_ref(t)
  next_ref = next_ref + 1
  refs[tostring(next_ref)] = t
  return tostring(next_ref)
end

local function count(t)
  local n = 0
  for _ in pairs(t) do
    n = n + 1
    if n >= 10000 then break end
  end
  return n
end

local function describe(name, v)
  local t = type(v)
  local text, ref
  if t == "string" then
    local s = #v > 400 and (v:sub(1, 400) .. "…") or v
    text = string.format("%q", s):gsub("\\\n", "\\n")
  elseif t == "table" then
    local mt = getmetatable(v)
    local ok, own = false, nil
    if type(mt) == "table" and rawget(mt, "__tostring") then ok, own = pcall(tostring, v) end
    local n = count(v)
    text = ok and tostring(own) or ((n == 0 and "{}") or ("{…} " .. n .. (n == 1 and " entry" or " entries")))
    if n > 0 or type(mt) == "table" then ref = new_ref({ table = v }) end
  elseif t == "function" then
    local info = getinfo(v, "S")
    text = info.what == "C" and "C function" or ("function " .. info.short_src .. ":" .. tostring(info.linedefined))
  else
    text = tostring(v)
  end
  return { name = name, text = text, kind = t, ref = ref }
end

local function key_name(k)
  if type(k) == "string" and k:match("^[%a_][%w_]*$") then return k end
  if type(k) == "string" then return "[" .. string.format("%q", k) .. "]" end
  return "[" .. tostring(k) .. "]"
end

local function children(r)
  local out = list({})
  if r.items then
    for _, item in ipairs(r.items) do out[#out + 1] = describe(item[1], item[2]) end
    return out
  end
  local t = r.table
  local keys = {}
  for k in pairs(t) do
    keys[#keys + 1] = k
    if #keys >= 1000 then break end
  end
  table.sort(keys, function(a, b)
    local ta, tb = type(a), type(b)
    if ta ~= tb then return ta == "number" or (ta == "string" and tb ~= "number") end
    if ta == "number" or ta == "string" then return a < b end
    return tostring(a) < tostring(b)
  end)
  for _, k in ipairs(keys) do out[#out + 1] = describe(key_name(k), rawget(t, k)) end
  local mt = getmetatable(t)
  if type(mt) == "table" then out[#out + 1] = describe("(metatable)", mt) end
  return out
end

----------------------------------------------------------------------- frames

-- The locals of the function at a level (seen from the caller of this), as
-- { {name, value}… }.
local function locals_at(level)
  level = level + 1
  local items, i = {}, 1
  while true do
    local name, value = getlocal(level, i)
    if not name then break end
    if name:sub(1, 1) ~= "(" then items[#items + 1] = { name, value } end
    i = i + 1
  end
  return items
end

local function upvalues_of(func)
  local items, i = {}, 1
  while func do
    local name, value = getupvalue(func, i)
    if not name then break end
    if name ~= "_ENV" and name ~= "" then items[#items + 1] = { name, value } end
    i = i + 1
  end
  return items
end

-- What a frame's code sees, for watches and conditions: its locals (the last of a
-- name wins), its upvalues, then the globals.
local function env_of(locals, upvalues)
  local names = {}
  for _, item in ipairs(upvalues) do names[item[1]] = { item[2] } end
  for _, item in ipairs(locals) do names[item[1]] = { item[2] } end
  return setmetatable({}, {
    __index = function(_, k)
      local v = names[k]
      if v then return v[1] end
      return _G[k]
    end,
  })
end

local frames = {}

local function snapshot()
  frames = {}
  local level = 3
  while true do
    local info = getinfo(level, "nSlf")
    if not info then break end
    if info.source ~= SELF and info.what ~= "C" then
      local f = {
        name = info.name or (info.what == "main" and "main chunk") or "function",
        file = path_of(info.source) or nil,
        line = info.currentline,
        locals = locals_at(level),
        upvalues = upvalues_of(info.func),
      }
      frames[#frames + 1] = f
    end
    level = level + 1
  end
end

local function evaluate(frame, text)
  local f = frames[(frame or 0) + 1]
  if not f then return { ok = false, error = "There is no such frame." } end
  local env = env_of(f.locals, f.upvalues)
  local chunk, err = compile("return " .. text, env, "=watch")
  if not chunk then chunk, err = compile(text, env, "=watch") end
  if not chunk then return { ok = false, error = err } end
  local r = pack(pcall(chunk))
  if not r[1] then return { ok = false, error = tostring(r[2]) } end
  if r.n < 2 then return { ok = true, value = { name = text, text = "nothing", kind = "nil" } } end
  local value = describe(text, r[2])
  if r.n > 2 then
    local texts = { value.text }
    for i = 3, r.n do texts[#texts + 1] = describe("", r[i]).text end
    value.text = table.concat(texts, ", ")
  end
  return { ok = true, value = value }
end

------------------------------------------------------------------------- pause

local function step(kind)
  step_thread = coroutine.running()
  -- Only the program's frames count, here and in the hook alike.
  step_depth = depth()
  mode = kind
end

local function pause_here(reason, message)
  refs, next_ref = {}, 0
  snapshot()
  local shown = list({})
  for i, f in ipairs(frames) do
    local scopes = list({})
    scopes[#scopes + 1] = { name = "Locals", text = "", kind = "", ref = new_ref({ items = f.locals }) }
    if #f.upvalues > 0 then
      scopes[#scopes + 1] = { name = "Upvalues", text = "", kind = "", ref = new_ref({ items = f.upvalues }) }
    end
    if i == 1 then
      scopes[#scopes + 1] = { name = "Globals", text = "", kind = "", ref = new_ref({ table = _G }) }
    end
    shown[#shown + 1] = { name = f.name, file = f.file, line = f.line, scopes = scopes }
  end
  send({ ev = "paused", reason = reason, message = message, frames = shown })
  while true do
    local c = receive()
    if c.cmd == "continue" then
      mode = "run"
      return
    elseif c.cmd == "step" then
      step(c.kind == "into" and "into" or (c.kind == "out" and "out" or "over"))
      return
    elseif c.cmd == "breakpoints" then
      set_breakpoints(c.list)
    elseif c.cmd == "expand" then
      local r = refs[tostring(c.ref)]
      send({ ev = "children", ref = tostring(c.ref), values = r and children(r) or list({}) })
    elseif c.cmd == "eval" then
      local r = evaluate(c.frame, c.text or "")
      r.ev = "evaluated"
      r.text = c.text
      send(r)
    end
  end
end

-- The commands sent while the program runs: pause, and new breakpoints.
local function poll()
  local f = io.open(DIR .. "/poke", "r")
  if not f then return end
  local n = tonumber(f:read("*l") or "") or 0
  f:close()
  while batches_read < n do
    local c = receive()
    if c.cmd == "pause" then
      mode = "pause"
    elseif c.cmd == "breakpoints" then
      set_breakpoints(c.list)
    end
  end
end

local function condition_holds(cond)
  -- From the hook: level 3 is the code the line is in.
  local info = getinfo(3, "f")
  local env = env_of(locals_at(3), upvalues_of(info and info.func))
  local chunk = compile("return " .. cond, env, "=condition")
  if not chunk then return true end
  local ok, v = pcall(chunk)
  return not ok or (v ~= nil and v ~= false)
end

local ticks = 0
hook = function(_, line)
  ticks = ticks + 1
  if ticks >= 1000 then
    ticks = 0
    poll()
  end
  local source = getinfo(2, "S").source
  if source == SELF then return end
  local reason
  if mode == "pause" then
    reason = "pause"
  elseif mode == "into" then
    reason = "step"
  elseif (mode == "over" or mode == "out") and coroutine.running() == step_thread then
    local d = depth()
    if (mode == "over" and d <= step_depth) or (mode == "out" and d < step_depth) then reason = "step" end
  end
  if not reason then
    local path = path_of(source)
    local here = path and breakpoints[path]
    local cond = here and here[line]
    if cond and (cond == true or condition_holds(cond)) then reason = "breakpoint" end
  end
  if reason then pause_here(reason) end
end

------------------------------------------------------------------- coroutines

-- A hook belongs to one coroutine: each new one gets it too.
local cocreate, coresume = coroutine.create, coroutine.resume
coroutine.create = function(f)
  local co = cocreate(f)
  sethook(co, hook, "l")
  return co
end
coroutine.wrap = function(f)
  local co = coroutine.create(f)
  return function(...)
    local r = pack(coresume(co, ...))
    if not r[1] then error(r[2], 0) end
    return unpack(r, 2, r.n)
  end
end

local exit = os.exit
os.exit = function(...)
  sethook()
  pcall(send, { ev = "ended" })
  return exit(...)
end

-------------------------------------------------------------------------- start

local program = arg and arg[1]
if not program then
  io.stderr:write("Say which Lua file to debug.\n")
  exit(2)
end
local args = { [0] = program, [-1] = arg[-1] }
for i = 2, #arg do args[i - 1] = arg[i] end
arg = args

local chunk, err = loadfile(program)
if not chunk then
  io.stderr:write(tostring(err), "\n")
  send({ ev = "ended" })
  exit(1)
end

send({ ev = "ready" })
while true do
  local c = receive()
  if c.cmd == "breakpoints" then
    set_breakpoints(c.list)
  elseif c.cmd == "run" then
    break
  end
end

local function on_error(e)
  sethook()
  local message = tostring(e)
  pcall(pause_here, "error", message)
  return debug.traceback(message, 2)
end

sethook(hook, "l")
local ok, trace = xpcall(function() return chunk(unpack(args, 1, #args)) end, on_error)
sethook()
io.stdout:flush()
if not ok then
  -- The traceback stops where the program's own frames end: the rest is ours.
  local lines = {}
  for l in tostring(trace):gmatch("[^\n]+") do
    if l:find("in function 'xpcall'", 1, true) or l:find("daedalus_debug.lua", 1, true) then break end
    lines[#lines + 1] = l
  end
  if lines[#lines] and lines[#lines]:find("(...tail calls...)", 1, true) then lines[#lines] = nil end
  io.stderr:write(table.concat(lines, "\n"), "\n")
end
send({ ev = "ended" })
inp:close()
out:close()
exit(ok and 0 or 1)
