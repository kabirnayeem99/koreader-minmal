-- Times the library, called through FFI, against the Lua. See stubs.lua for the environment.
-- Usage: luajit bench.lua          everything, in a warm loop
--        luajit bench.lua cold     the first fingerprint of a fresh process, as when a book opens
local T = dofile((arg[0]:match("^(.*/)") or "./") .. "stubs.lua")

local dir = T.patchesDir(T.env("NATIVE_LIB"))
local stock_md5 = T.util.partialMD5
dofile(dir .. "2-native-md5.lua")
local native_md5 = T.util.partialMD5
local original, patched = T.betterSearch(), T.betterSearch()
assert(native_md5 ~= stock_md5 and dofile(dir .. "native-search.lua").install(patched))

if arg[1] then
    local path = dir .. "book"
    T.write(path, ("0123456789abcdef"):rep(5 * 1024 * 1024 / 16))
    local run = arg[1] == "cold" and stock_md5 or native_md5
    local start = os.clock()
    run(path)
    io.write(("%.0f "):format((os.clock() - start) * 1e6))
    os.execute("rm -rf '" .. dir .. "'")
    if arg[1] == "cold" then os.execute(("'%s' '%s' cold-rust"):format(arg[-1], arg[0])) end
    return
end

local function time(rounds, body)
    local best = math.huge
    for _ = 1, 3 do
        local start = os.clock()
        for i = 1, rounds do body(i) end
        best = math.min(best, os.clock() - start)
    end
    return best / rounds * 1e6
end

local function report(what, lua, rust)
    print(("%-42s Lua %9.2f us   Rust %8.2f us   %5.1fx"):format(what, lua, rust, lua / rust))
end

for _, size in ipairs{ 2000, 300 * 1024, 5 * 1024 * 1024, 40 * 1024 * 1024 } do
    local path = dir .. "book"
    T.write(path, ("0123456789abcdef"):rep(size / 16))
    report(("fingerprint, %d KiB (cached file)"):format(size / 1024),
        time(400, function() stock_md5(path) end), time(400, function() native_md5(path) end))
end

-- Names differ from one another so that LuaJIT cannot reuse an interned result.
local function names(stem)
    local t = {}
    for i = 1, 2000 do t[i] = stem .. " " .. i .. ".epub" end
    return t
end
for _, case in ipairs{
    { "ASCII", "The Left Hand of Darkness - Le Guin", "dark*guin" },
    { "Latin accents", "Les Misérables – Éditions Gallimard", "miser*gall" },
    { "Bengali", "পথের পাঁচালী - বিভূতিভূষণ বন্দ্যোপাধ্যায়", "পাঁচালী*ভূষণ" },
    { "Urdu", "آگ کا دریا - قرۃ العین حیدر", "دریا*حیدر" },
} do
    local list, query = names(case[2]), case[3]
    local function search(M)
        local pattern = M.buildPattern(M.fold(query, false))
        return time(#list, function(i) M.matches(M.fold(list[i], false), pattern) end)
    end
    report("search, per name, " .. case[1], search(original), search(patched))
end

local long = ("a"):rep(96) .. ".txt"
local query = "*a*a*a*b"
local function once(M)
    local pattern = M.buildPattern(query)
    local start = os.clock()
    assert(not M.matches(long, pattern))
    return (os.clock() - start) * 1e6
end
report("search, " .. query .. " on one 100-byte name", once(original), once(patched))

os.execute("rm -rf '" .. dir .. "'")
