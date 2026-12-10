-- The speed benchmark's Lua rows (patina-manifold's docs/performance.md): the five kernels as a Lua
-- programmer writes them, for Lua 5.4 and LuaJIT 2.1 alike. LuaJIT is Lua 5.1, which
-- has no `//`: run.lua turns each `a // b` here into `math.floor(a / b)` before
-- LuaJIT loads this file, so neither pays for a helper call.

local INTS_N = 100000
local FLOATS_SIDE = 400
local FLOATS_ITERS = 100
local STRUCTS_STEPS = 300000
local MAPS_DRAWS = 100000
local MAPS_BUCKETS = 256
local STRINGS_KEYS = 100000

local function ints(top)
  local total = 0
  for start = 1, top do
    local n = start
    while n ~= 1 do
      if n % 2 == 0 then
        n = n // 2
      else
        n = 3 * n + 1
      end
      total = total + 1
    end
  end
  return total
end

local function floats(side, most)
  local inside = 0
  for py = 0, side - 1 do
    local ci = py * 2.0 / side - 1.0
    for px = 0, side - 1 do
      local cr = px * 3.0 / side - 2.0
      local zr, zi, i = 0.0, 0.0, 0
      while i < most and zr * zr + zi * zi <= 4.0 do
        local t = zr * zr - zi * zi + cr
        zi = 2.0 * zr * zi + ci
        zr = t
        i = i + 1
      end
      if i == most then
        inside = inside + 1
      end
    end
  end
  return inside
end

local V = {}
V.__index = V

function V.new(x, y, z)
  return setmetatable({ x = x, y = y, z = z }, V)
end

function V:plus(other)
  return V.new(self.x + other.x, self.y + other.y, self.z + other.z)
end

function V:times(k)
  return V.new(self.x * k, self.y * k, self.z * k)
end

function V:dot(other)
  return self.x * other.x + self.y * other.y + self.z * other.z
end

local function structs(count)
  local pos = V.new(1.0, 0.5, -0.25)
  local vel = V.new(0.0, 1.0, 0.0)
  local dt = 0.001
  local energy = 0.0
  for _ = 1, count do
    local acc = pos:times(-4.0):plus(vel:times(-0.1))
    vel = vel:plus(acc:times(dt))
    pos = pos:plus(vel:times(dt))
    energy = energy + vel:dot(vel) + 4.0 * pos:dot(pos)
  end
  return math.floor(energy * 1000.0)
end

local function maps(draws, buckets)
  local counts = {}
  local seed = 12345
  for _ = 1, draws do
    seed = seed * 16807 % 2147483647
    local key = seed % buckets
    counts[key] = (counts[key] or 0) + 1
  end
  local check = 0
  for key, count in pairs(counts) do
    check = check + key * count
  end
  return check
end

local function strings(count)
  local hits = 0
  for i = 1, count do
    local key = "quest" .. (i % 97) .. "/task" .. (i % 13)
    if key:sub(1, 6) == "quest1" then
      hits = hits + 1
    end
    if key:sub(1, 8) == "quest42/" then
      if key:sub(9) == "task7" then
        hits = hits + 1000
      end
    end
  end
  return hits
end

return {
  { "ints", function() return ints(INTS_N) end },
  { "floats", function() return floats(FLOATS_SIDE, FLOATS_ITERS) end },
  { "structs", function() return structs(STRUCTS_STEPS) end },
  { "maps", function() return maps(MAPS_DRAWS, MAPS_BUCKETS) end },
  { "strings", function() return strings(STRINGS_KEYS) end },
}
