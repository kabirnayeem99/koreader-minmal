-- Every way the library can be unusable must leave the Lua in charge, logged once.
-- Usage: luajit fallback.lua. Besides stubs.lua's environment:
--   ARM_LIB    the library built for the Kindle
--   PANIC_LIB  the native library built with --features panic-test
local T = dofile((arg[0]:match("^(.*/)") or "./") .. "stubs.lua")
local ffi = require("ffi")

local checks = 0
local function check(what, condition)
    checks = checks + 1
    assert(condition, what .. "\n log: " .. table.concat(T.log, "\n "))
end

local stock_md5 = T.util.partialMD5
local ffi_load = ffi.load

-- Loads the fingerprint patch from a fresh patches directory, and runs `body` with it.
local function scenario(library, body)
    package.loaded.koreader_native = nil
    T.util.partialMD5 = stock_md5
    T.log = {}
    local dir = T.patchesDir(library)
    local sample = dir .. "sample"
    T.write(sample, ("kindle"):rep(1000))
    local expected = stock_md5(sample)
    dofile(dir .. "2-native-md5.lua")
    body(dir, sample, expected)
    for _ = 1, 3 do check("same fingerprint", T.util.partialMD5(sample) == expected) end
    ffi.load = ffi_load
    os.execute("rm -rf '" .. dir .. "'")
end

local function unavailable(what)
    check(what .. ": not installed", T.util.partialMD5 == stock_md5)
    check(what .. ": logged once", #T.log == 1)
end

local garbage = os.tmpname()
T.write(garbage, "\127ELF" .. ("\0"):rep(100))

scenario(nil, function() unavailable("missing") end)
scenario(garbage, function() unavailable("not a library") end)

-- A library is loaded once: a second patch or module sees the same failure without a new attempt.
scenario(nil, function(dir)
    local attempts = 0
    ffi.load = function(...) attempts = attempts + 1; return ffi_load(...) end
    local search = dofile(dir .. "native-search.lua")
    local M = { fold = string.upper, buildPattern = string.rep, matches = string.find }
    check("search refuses", search.install(M) == false and search.install(M) == false)
    check("functions untouched", M.fold == string.upper and M.matches == string.find)
    check("no retry", attempts == 0 and #T.log == 1)
end)

-- The library answers, but wrongly: stand-ins for another ABI and for errors at run time.
local function fake(functions)
    return function()
        package.loaded.koreader_native = nil
        ffi.load = function() return functions end
    end
end
for what, functions in pairs{
    ["wrong ABI"] = { kn_abi_version = function() return 2 end },
    ["panic = abort build"] = { kn_abi_version = function() return 0 end },
    ["missing symbol"] = setmetatable({}, { __index = function() error("undefined symbol") end }),
} do
    fake(functions)()
    scenario(nil, function() unavailable(what) end)
end
for what, result in pairs{ ["read error"] = -5, panic = -2 } do
    fake{ kn_abi_version = function() return 1 end, kn_partial_md5 = function() return result end }()
    scenario(nil, function(_, sample, expected)
        for _ = 1, 3 do check(what, T.util.partialMD5(sample) == expected) end
        check(what .. " logged once", #T.log == 1)
    end)
end

-- The built library: unreadable files are silent, a real panic is caught.
scenario(T.env("NATIVE_LIB"), function(dir)
    check("installed", T.util.partialMD5 ~= stock_md5)
    check("unreadable gives nil", T.util.partialMD5(dir .. "missing") == nil and #T.log == 0)
end)
scenario(T.env("PANIC_LIB"), function()
    ffi.cdef[[int32_t kn_test_panic(void);]]
    local suffix = ffi.os == "OSX" and "dylib" or "so"
    local lib = ffi_load(T.env("PANIC_LIB"))
    check("panic caught in " .. suffix, lib.kn_test_panic() == -2 and lib.kn_test_panic() == -2)
end)

-- A child forked after the library has been used can use it too.
scenario(T.env("NATIVE_LIB"), function(_, sample, expected)
    ffi.cdef[[int fork(void); int waitpid(int, int *, int); void _exit(int);]]
    check("before fork", T.util.partialMD5(sample) == expected)
    local child = ffi.C.fork()
    if child == 0 then
        ffi.C._exit(package.loaded.koreader_native.partialMD5(sample) == expected and 0 or 1)
    end
    local status = ffi.new("int[1]")
    check("forked child", child > 0 and ffi.C.waitpid(child, status, 0) == child and status[0] == 0)
end)

-- The check that runs before dlopen on the Kindle, on the file built for it.
local arm = T.env("ARM_LIB")
local Native = package.loaded.koreader_native
local data = T.read(arm)
check("the Kindle library passes", Native.checkElf(arm) == nil)
for _, length in ipairs{ 0, 3, 51, 52, 4096, math.floor(#data / 2), #data - 1 } do
    T.write(garbage, data:sub(1, length))
    check("cut to " .. length, Native.checkElf(garbage) ~= nil)
end
T.write(garbage, data:sub(1, 18) .. "\62\0" .. data:sub(21))
check("wrong processor", Native.checkElf(garbage) == "built for another processor")
check("this machine's library", Native.checkElf(T.env("NATIVE_LIB")) ~= nil)
check("a ._ file is not a library", Native.checkElf(T.lua_dir .. "koreader-native.lua") ~= nil)

-- KOReader runs files matching this; the helpers and macOS's ._ files must not.
for name, runs in pairs{ ["2-native-md5.lua"] = true, ["._2-native-md5.lua"] = false,
        ["koreader-native.lua"] = false, ["native-search.lua"] = false } do
    check(name, (name:match("^2%d*%-") ~= nil) == runs)
end

os.remove(garbage)
print(("PASS: %d checks"):format(checks))
