-- Runs kernels.lua under this interpreter: each kernel WARM times, then timed RUNS
-- times in-process with os.clock (the standard library's only clock; the run is
-- single-threaded and pinned, so its CPU time is its wall time). One JSON line per
-- kernel on stdout.
--
--   lua5.4 run.lua <kernels.lua> [kernel...]
--   luajit run.lua <kernels.lua> [kernel...]

-- BENCH_WARM and BENCH_RUNS change them, for a quick check of the answers.
local WARM = tonumber(os.getenv("BENCH_WARM") or "3")
local RUNS = tonumber(os.getenv("BENCH_RUNS") or "9")

local path = arg[1]
local file = assert(io.open(path, "r"))
local source = file:read("a") or file:read("*a")
file:close()

local lang = "lua54"
if jit then
  lang = "luajit"
  -- Lua 5.1 has no `//`: write each integer floor division the way 5.1 code does.
  source = source:gsub("([%w_]+) // ([%w_]+)", "math.floor(%1 / %2)")
end
local load_source = loadstring or load
local kernels = assert(load_source(source, "=kernels.lua"))()

local only = {}
for i = 2, #arg do
  only[arg[i]] = true
end

for _, entry in ipairs(kernels) do
  local name, kernel = entry[1], entry[2]
  if next(only) == nil or only[name] then
    -- The first warm-up run gives the answer the measured runs must repeat.
    local result = kernel()
    for _ = 2, WARM do
      kernel()
    end
    local runs = {}
    for r = 1, RUNS do
      local started = os.clock()
      local got = kernel()
      runs[r] = string.format("%.1f", (os.clock() - started) * 1e6)
      assert(got == result, name .. " gave two answers")
    end
    io.write(string.format('{"lang": "%s", "kernel": "%s", "result": %d, "runs_us": [%s]}\n',
      lang, name, result, table.concat(runs, ", ")))
    io.flush()
  end
end
