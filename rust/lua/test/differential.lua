-- Compares the library, loaded through the real Lua wrappers, with the Lua it replaces.
-- Usage: luajit differential.lua [random strings] [random files]. See stubs.lua for the environment.
local T = dofile((arg[0]:match("^(.*/)") or "./") .. "stubs.lua")

local strings = tonumber(arg[1]) or 200000
local files = tonumber(arg[2]) or 600
math.randomseed(1)

local dir = T.patchesDir(T.env("NATIVE_LIB"))
local stock_md5 = T.util.partialMD5
dofile(dir .. "2-native-md5.lua")
local patched_md5 = T.util.partialMD5
assert(patched_md5 ~= stock_md5, "fingerprint patch did not install: " .. table.concat(T.log, "\n"))
local native = package.loaded.koreader_native

local failures = 0
local function check(what, expected, got, detail)
    if expected ~= got then
        failures = failures + 1
        if failures <= 20 then
            local function hex(s)
                return type(s) == "string" and s:sub(1, 200):gsub(".", function(c)
                    return string.format("%02x ", c:byte())
                end) or tostring(s)
            end
            print("MISMATCH " .. what, "\n expected", hex(expected), "\n got     ", hex(got),
                "\n input   ", hex(detail))
        end
    end
end

-- Fingerprints ------------------------------------------------------------------------------------

local function randomBytes(n)
    local chunk = {}
    for i = 1, math.min(n, 4099) do chunk[i] = string.char(math.random(0, 255)) end
    chunk = table.concat(chunk)
    return chunk:rep(math.floor(n / 4099) + 1):sub(1, n)
end

local sizes = { 0, 1, 2 }
for i = 0, 6 do
    local offset = 1024 * 4 ^ i
    for _, delta in ipairs{ -1025, -1024, -1, 0, 1, 1023, 1024, 1025 } do
        if offset + delta >= 0 then sizes[#sizes + 1] = offset + delta end
    end
end
for _ = #sizes + 1, files do
    sizes[#sizes + 1] = math.floor(2 ^ (math.random() * 19))
end
local sample = dir .. "sample"
for _, size in ipairs(sizes) do
    T.write(sample, randomBytes(size))
    local expected = stock_md5(sample)
    check("fingerprint of " .. size .. " bytes", expected, native.partialMD5(sample))
end
-- Sparse files around the large offsets, to the last one and past 2 GiB.
for _, size in ipairs{ 4 ^ 10 + 5, 4 ^ 12 + 1024, 4 ^ 15, 4 ^ 15 + 700, 3 * 4 ^ 15 } do
    local file = assert(io.open(sample, "wb"))
    file:seek("set", size - 1)
    file:write("z")
    file:close()
    check("fingerprint of sparse " .. size, stock_md5(sample), native.partialMD5(sample))
end
for _, path in ipairs{ dir .. "missing", dir, "", sample .. "\0hidden", dir .. ("x"):rep(300),
        dir .. ("y/"):rep(3000), "/dev/null" } do
    check("patched fingerprint", stock_md5(path), patched_md5(path), path)
end
for _, name in ipairs{ "বাংলা \224\167\159.epub", "বাংলা \224\166\175\224\166\188.epub", "اردو کتاب.pdf" } do
    T.write(dir .. name, name)
    check("fingerprint by name", stock_md5(dir .. name), patched_md5(dir .. name), name)
end
check("nil path", select("#", stock_md5(nil)), select("#", patched_md5(nil)))
print(("fingerprint: %d files compared"):format(#sizes + 5))

-- Folding and matching ----------------------------------------------------------------------------

local original = T.betterSearch()
local patched = T.betterSearch()
assert(dofile(dir .. "native-search.lua").install(patched), "search module did not install")

local bit = require("bit")
local function utf8char(cp)
    if cp < 0x80 then return string.char(cp) end
    local bytes, limit = {}, 0x40
    while cp >= limit do
        table.insert(bytes, 1, 0x80 + cp % 0x40)
        cp = math.floor(cp / 0x40)
        limit = limit / 2
    end
    local lead = bit.band(bit.bnot(limit * 2 - 1), 0xFF)
    return string.char(lead + cp, unpack(bytes))
end

local function compareFold(s)
    for _, cs in ipairs{ false, true } do
        local expected = original.fold(s, cs)
        check(cs and "fold (case)" or "fold", expected, patched.fold(s, cs), s)
        -- ASCII never reaches the library through the wrapper, so ask it directly too.
        if not s:find("[\128-\255]") then check("ascii fold", expected, native.fold(s, cs), s) end
    end
end

-- Every code point alone, and between characters it could combine with.
local count = 0
for cp = 0, 0x10FFFF do
    if cp < 0xD800 or cp > 0xDFFF then
        local c = utf8char(cp)
        compareFold("\195\169" .. c)
        compareFold(c .. "\204\129\204\163")
        compareFold("A" .. c)
        count = count + 1
    end
end
print(("fold: all %d code points"):format(count))

local pools = {
    ascii = { "a", "b", "A", "Z", "1", " ", ".", "-", "(", ")", "[", "]", "%", "+", "^", "$", "*", "?", "\t", "\n", "\1", "\127" },
    latin = { "é", "É", "ß", "İ", "ı", "ﬁ", "Å", "K", "Ω", "ǅ", "ſ", "＊", "？", "Ａ", "½", "…", "﷼" },
    marks = { 0x300, 0x301, 0x308, 0x323, 0x327, 0x338, 0x345, 0x5B0, 0x653, 0x654, 0x655, 0x93C, 0x9BC, 0x9CD, 0xF71, 0xF72, 0xF74, 0x3099, 0x1D165, 0x1D16E },
    bengali = { 0x9A1, 0x9A2, 0x9AF, 0x9DC, 0x9DD, 0x9DF, 0x9BC, 0x9BE, 0x9C7, 0x9CB, 0x9D7, 0x995 },
    arabic = { 0x627, 0x622, 0x623, 0x648, 0x64A, 0x649, 0x643, 0x647, 0x6A9, 0x6C1, 0x6C2, 0x6CC, 0x6D2, 0x6D3, 0x640, 0x64B, 0x670, 0xFEFB, 0xFDF2, 0xFDFA },
    other = { 0x1100, 0x1161, 0x11A8, 0x11A7, 0xAC00, 0x3131, 0xFF76, 0xFF9E, 0x390, 0x3A3, 0x200C, 0x200D, 0xAD, 0x34F, 0xFEFF, 0x2126, 0x212A, 0x1E9E, 0x13A0, 0x10400, 0x1F600, 0x105D2, 0x105DA, 0x16D63, 0x16D67 },
    invalid = { "\128", "\191", "\192", "\193", "\194", "\224\128", "\226\130", "\237\160\128", "\240\144", "\244\144\128\128", "\245", "\255", "\0" },
}
local names = {}
for name in pairs(pools) do names[#names + 1] = name end
table.sort(names)

local function randomPiece()
    if math.random(50) == 1 then
        local cp = math.random(0, 0x10FFFF)
        if cp >= 0xD800 and cp <= 0xDFFF then cp = 0x41 end
        return utf8char(cp)
    end
    local pool = pools[names[math.random(#names)]]
    local piece = pool[math.random(#pool)]
    return type(piece) == "number" and utf8char(piece) or piece
end

local function randomString(max)
    local t = {}
    for i = 1, math.random(0, max) do t[i] = randomPiece() end
    return table.concat(t)
end

for _ = 1, strings do compareFold(randomString(16)) end
print(("fold: %d random strings"):format(strings))

-- A query is often a slice of the name with wildcards put in, so that matches are common.
local function randomQuery(name)
    if math.random(4) == 1 then return randomString(4) end
    local from = math.random(1, #name + 1)
    local query = name:sub(from, from + math.random(0, 12))
    local edits = math.random(0, 3)
    for _ = 1, edits do
        local at = math.random(0, #query)
        query = query:sub(1, at) .. (math.random(2) == 1 and "*" or "?") .. query:sub(at + math.random(1, 2))
    end
    return query
end

local found, compared, lua_errors = 0, 0, 0
local function compareMatch(name, query, cs)
    local folded_name = original.fold(name, cs)
    local folded_query = original.fold(query, cs)
    local ok, expected = pcall(original.matches, folded_name, original.buildPattern(folded_query))
    local got = patched.matches(patched.fold(name, cs), patched.buildPattern(patched.fold(query, cs)))
    if ok then
        check("match", expected, got, name .. " || " .. query)
        compared = compared + 1
        if expected then found = found + 1 end
    else
        lua_errors = lua_errors + 1
    end
end
for _, name in ipairs{ "", "a", "é", "a\0b", ("long title é "):rep(400) } do
    for _, query in ipairs{ "", "*", "**", "?", "??", "*?*", "a*b", "é?", ("?"):rep(40), ("a"):rep(200) } do
        compareMatch(name, query, false)
        compareMatch(name, query, true)
    end
end
for i = 1, strings do
    local name = randomString(20)
    compareMatch(name, randomQuery(name), i % 2 == 0)
end
print(("match: %d compared, %d found, %d where the Lua pattern itself errors"):format(compared, found, lua_errors))

check("fold nil", original.fold(nil), patched.fold(nil))
check("fold empty", original.fold(""), patched.fold(""))
local pattern = original.buildPattern("a")
local ok_stock = pcall(original.matches, nil, pattern)
check("nil text", ok_stock, (pcall(patched.matches, nil, patched.buildPattern("a"))))

os.execute("rm -rf '" .. dir .. "'")
if #T.log > 0 then print("logged:\n " .. table.concat(T.log, "\n ")) end
print(failures == 0 and "PASS" or ("FAIL: " .. failures .. " mismatches"))
os.exit(failures == 0 and 0 or 1)
