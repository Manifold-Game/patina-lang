# The speed benchmark's GDScript rows (patina-manifold's docs/performance.md): the five kernels as a
# GDScript programmer writes them, typed (Godot 4), with the sizes and answers of every
# other row. `structs` is a class with methods, as in every other language; Godot's
# built-in Vector3 (C++) would be faster and is not what the kernel measures. Run
# headless; each kernel prints one JSON line (Godot prints its banner too, which
# run.sh filters out):
#
#   godot --headless --script gdscript/kernels.gd -- <warm> <runs>
#
# Not yet run: Godot is not installed on the benchmark machine (patina-manifold's docs/performance.md,
# "Not measured").
extends SceneTree

const INTS_N := 100000
const FLOATS_SIDE := 400
const FLOATS_ITERS := 100
const STRUCTS_STEPS := 300000
const MAPS_DRAWS := 100000
const MAPS_BUCKETS := 256
const STRINGS_KEYS := 100000


class V:
	var x: float
	var y: float
	var z: float

	func _init(px: float, py: float, pz: float) -> void:
		x = px
		y = py
		z = pz

	func plus(o: V) -> V:
		return V.new(x + o.x, y + o.y, z + o.z)

	func times(k: float) -> V:
		return V.new(x * k, y * k, z * k)

	func dot(o: V) -> float:
		return x * o.x + y * o.y + z * o.z


func ints(top: int) -> int:
	var total := 0
	for start in range(1, top + 1):
		var n := start
		while n != 1:
			if n % 2 == 0:
				@warning_ignore("integer_division")
				n = n / 2
			else:
				n = 3 * n + 1
			total += 1
	return total


func floats(side: int, most: int) -> int:
	var inside := 0
	for py in range(side):
		var ci := py * 2.0 / side - 1.0
		for px in range(side):
			var cr := px * 3.0 / side - 2.0
			var zr := 0.0
			var zi := 0.0
			var i := 0
			while i < most and zr * zr + zi * zi <= 4.0:
				var t := zr * zr - zi * zi + cr
				zi = 2.0 * zr * zi + ci
				zr = t
				i += 1
			if i == most:
				inside += 1
	return inside


func structs(count: int) -> int:
	var pos := V.new(1.0, 0.5, -0.25)
	var vel := V.new(0.0, 1.0, 0.0)
	var dt := 0.001
	var energy := 0.0
	for _step in range(count):
		var acc := pos.times(-4.0).plus(vel.times(-0.1))
		vel = vel.plus(acc.times(dt))
		pos = pos.plus(vel.times(dt))
		energy += vel.dot(vel) + 4.0 * pos.dot(pos)
	return int(floor(energy * 1000.0))


func maps(draws: int, buckets: int) -> int:
	var counts := {}
	var seed := 12345
	for _draw in range(draws):
		seed = seed * 16807 % 2147483647
		var key := seed % buckets
		counts[key] = counts.get(key, 0) + 1
	var check := 0
	for key in counts:
		check += key * counts[key]
	return check


func strings(count: int) -> int:
	var hits := 0
	for i in range(1, count + 1):
		var key := "quest" + str(i % 97) + "/task" + str(i % 13)
		if key.begins_with("quest1"):
			hits += 1
		if key.begins_with("quest42/"):
			if key.substr(8) == "task7":
				hits += 1000
	return hits


func _init() -> void:
	var args := OS.get_cmdline_user_args()
	var warm := int(args[0]) if args.size() > 0 else 3
	var runs := int(args[1]) if args.size() > 1 else 9
	var kernels := [
		["ints", func() -> int: return ints(INTS_N)],
		["floats", func() -> int: return floats(FLOATS_SIDE, FLOATS_ITERS)],
		["structs", func() -> int: return structs(STRUCTS_STEPS)],
		["maps", func() -> int: return maps(MAPS_DRAWS, MAPS_BUCKETS)],
		["strings", func() -> int: return strings(STRINGS_KEYS)],
	]
	for k in kernels:
		var name: String = k[0]
		var kernel: Callable = k[1]
		# The first warm-up run gives the answer the measured runs must repeat.
		var result: int = kernel.call()
		for _w in range(warm - 1):
			kernel.call()
		var times := PackedStringArray()
		for _r in range(runs):
			var started := Time.get_ticks_usec()
			var got: int = kernel.call()
			times.append("%.1f" % float(Time.get_ticks_usec() - started))
			assert(got == result, name + " gave two answers")
		print('{"lang": "gdscript", "kernel": "%s", "result": %d, "runs_us": [%s]}' % [name, result, ", ".join(times)])
	quit()
