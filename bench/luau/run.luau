-- The speed benchmark's Luau rows (patina-manifold's docs/performance.md): lua/kernels.lua, which Luau
-- runs as it is (Luau has `//`, and its numbers are doubles, exact to 2^53, past every
-- value these kernels make). The Luau CLI has no `io` and no `os.getenv`, so the
-- warm-up and measured counts and the row's name come as arguments, and each kernel
-- prints one JSON line. Timed in-process with os.clock, as run.lua times Lua's.
--
--   luau -O2 luau/run.luau -a <warm> <runs> luau
--   luau -O2 --codegen luau/run.luau -a <warm> <runs> luau-codegen
--
-- Not yet run: Luau is not installed on the benchmark machine (patina-manifold's docs/performance.md,
-- "Not measured").

local warmArg, runsArg, langArg = ...
local WARM = tonumber(warmArg) or 3
local RUNS = tonumber(runsArg) or 9
local LANG = langArg or "luau"

local kernels = require("../lua/kernels")

for _, entry in ipairs(kernels) do
	local name, kernel = entry[1], entry[2]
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
	print(string.format('{"lang": "%s", "kernel": "%s", "result": %d, "runs_us": [%s]}',
		LANG, name, result, table.concat(runs, ", ")))
end
