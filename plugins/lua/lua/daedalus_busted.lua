-- Daedalus Lua's output for busted: what busted's own terminal output prints, and the
-- results as JSON in the file named by DAEDALUS_TEST_REPORT, for the Tests window.
--   busted -o /path/daedalus_busted.lua spec

local report_path = os.getenv("DAEDALUS_TEST_REPORT")

local function quote(s)
  s = tostring(s)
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

local function encode(v)
  local t = type(v)
  if t == "table" then
    if #v > 0 or next(v) == nil then
      local out = {}
      for i = 1, #v do out[i] = encode(v[i]) end
      return "[" .. table.concat(out, ",") .. "]"
    end
    local out = {}
    for k, x in pairs(v) do out[#out + 1] = quote(k) .. ":" .. encode(x) end
    return "{" .. table.concat(out, ",") .. "}"
  elseif t == "number" then
    return string.format("%.17g", v)
  elseif t == "boolean" then
    return tostring(v)
  elseif v == nil then
    return "null"
  end
  return quote(v)
end

local clock = os.clock
do
  local ok, system = pcall(require, "system")
  if ok and system.monotime then clock = system.monotime end
end

return function(options)
  local busted = require("busted")
  -- The terminal's output, as without us: utfTerminal, or the one asked for.
  local inner = os.getenv("DAEDALUS_BUSTED_OUTPUT") or "utfTerminal"
  local ok, make = pcall(require, "busted.outputHandlers." .. inner)
  if not ok then make = require("busted.outputHandlers.plainTerminal") end
  local handler = make(options)

  local examples, errors = {}, {}
  local started, failed = {}, {}
  local last_write = 0

  local function write()
    if not report_path then return end
    local f = io.open(report_path, "w")
    if not f then return end
    f:write(encode({ tool = "busted", examples = examples, errors = errors }))
    f:close()
    last_write = clock()
  end

  local function groups_of(element)
    local names = {}
    local parent = busted.parent(element)
    while parent and parent.descriptor ~= "file" and (parent.name or parent.descriptor) do
      table.insert(names, 1, parent.name or parent.descriptor)
      parent = busted.parent(parent)
    end
    return names
  end

  local function where(trace)
    if not trace then return nil, nil end
    local src = trace.source or trace.short_src or ""
    if src:sub(1, 1) == "@" then src = src:sub(2) end
    return src, trace.currentline
  end

  -- Lines of a traceback that name a place: "spec/cart_spec.lua:12: in …".
  local function backtrace(debug_info)
    local out = {}
    if debug_info then
      local file, line = where(debug_info)
      local seen = {}
      local function add(place)
        if not seen[place] then
          seen[place] = true
          out[#out + 1] = place .. ":"
        end
      end
      if file and line and line > 0 then add(file .. ":" .. line) end
      for l in tostring(debug_info.traceback or ""):gmatch("[^\n]+") do
        local place = l:match("^%s*(.-:%d+):")
        if place then add(place) end
      end
    end
    return out
  end

  busted.subscribe({ "test", "start" }, function(element)
    started[element] = clock()
    return nil, true
  end)

  local function fault(element, _, message, debug_info)
    failed[element] = { message = tostring(message or ""), backtrace = backtrace(debug_info) }
    return nil, true
  end
  busted.subscribe({ "failure", "it" }, fault)
  busted.subscribe({ "error", "it" }, fault)

  -- Errors outside a test: a file that does not load, an error in describe or a hook.
  local function outside(element, _, message, debug_info)
    if element.descriptor == "it" then return nil, true end
    local file = element.descriptor == "file" and element.name or where(element.trace or debug_info)
    local text = tostring(message or "")
    if file and file ~= "" and text:sub(1, #file) ~= file then text = file .. ": " .. text end
    errors[#errors + 1] = text
    return nil, true
  end
  busted.subscribe({ "failure" }, outside)
  busted.subscribe({ "error" }, outside)

  busted.subscribe({ "test", "end" }, function(element, _, status)
    local file, line = where(element.trace)
    local f = failed[element] or {}
    local status_word = ({ success = "passed", pending = "pending", failure = "failed", error = "failed" })[status]
      or "failed"
    local millis = started[element] and (clock() - started[element]) * 1000 or nil
    examples[#examples + 1] = {
      file = file or "",
      line = line,
      groups = groups_of(element),
      name = element.name or "",
      status = status_word,
      millis = millis,
      message = f.message or "",
      backtrace = f.backtrace or {},
    }
    if clock() - last_write > 0.5 then write() end
    return nil, true
  end)

  busted.subscribe({ "suite", "end" }, function()
    write()
    return nil, true
  end)

  return handler
end
