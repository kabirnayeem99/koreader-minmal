-- Checks ../2-lookup-fallback.lua with KOReader faked and a real sdcv.
--   luajit lookup-fallback.lua <path to the Rust sdcv>
local sdcv = assert(arg[1], "pass the path of the sdcv binary")
local patch = (arg[0]:match("^(.*)/") or ".") .. "/../2-lookup-fallback.lua"

local env, ext_dir, version_output, asked = {}, false, nil, 0
local real_popen = io.popen
io.popen = function(command)
    assert(command:find("--version", 1, true), command)
    asked = asked + 1
    local text = version_output
    return { read = function() return text end, close = function() end }
end

package.loaded.logger = { warn = function(...) print("warn:", ...) end, dbg = function() end }
package.loaded.ffi = { C = {
    setenv = function(name, value) env[name] = value end,
    unsetenv = function(name) env[name] = nil end,
} }
package.loaded["ffi/posix_h"] = true
package.loaded.device = { isAndroid = function() return false end }
package.loaded["libs/libkoreader-lfs"] = { attributes = function() return ext_dir and "directory" or nil end }

-- What the fake lookups answer, by word, and what was asked of them.
local entries, runs, cancel, fail = {}, {}, false, false
local function result(word) return { dict = "U", word = word, definition = "d" } end
local RD = {}
function RD.startSdcv(_, word)
    table.insert(runs, { word = word, env = env.SDCV_URDU_BASE_FORMS })
    if fail then error("boom") end
    if entries[word] then return { result(word) } end
    return { { dict = "Not available", word = word, definition = "No results.", no_result = true } }
end
function RD.rawSdcv(_, words, names, fuzzy)
    table.insert(runs, { words = words, names = names, fuzzy = fuzzy })
    if cancel == "error" then error("boom") end
    local all = {}
    for i, word in ipairs(words) do all[i] = entries[word] and { result(word), result(word) } or {} end
    return cancel == true, all
end
package.loaded["apps/reader/modules/readerdictionary"] = RD

local function load_patch(version)
    version_output, asked, RD._lookup_fallback_patched = version, 0, nil
    RD.startSdcv = RD.original or RD.startSdcv
    RD.original = RD.startSdcv
    dofile(patch)
    assert(RD._lookup_fallback_patched, "patch not applied")
end
local function look(word, names, fuzzy)
    runs = {}
    return RD.startSdcv({ data_dir = "data/dict", rawSdcv = RD.rawSdcv }, word, names, fuzzy)
end

entries = { ["تکنا"] = true, ["تکا"] = true, word = true }

-- The original sdcv: one extra run with every guess, the first with results wins.
load_patch("Console version of Stardict, version 0.5.5\n")
local names = { "U" }
local found = look("تکتے", names, true)
assert(#found == 1 and found[1].word == "تکنا", "first guess with results, without duplicates")
assert(#runs == 2 and runs[2].names == names and runs[2].fuzzy == true and runs[1].env == nil)
assert(#runs[2].words <= 14)
assert(look("تکنا")[1].word == "تکنا" and #runs == 1, "a hit costs nothing")
assert(look("ڈڈڈے")[1].no_result and #runs == 2)
assert(look("café")[1].no_result and #runs == 1, "other scripts are left alone")
assert(look("")[1].no_result and #runs == 1)
cancel = true
local cancelled = look("تکتے")
assert(cancelled[1].no_result and cancelled.lookup_cancelled, "cancelled stays cancelled")
cancel = "error"
assert(look("تکتے")[1].no_result, "an error keeps the original result")
cancel = false
assert(asked == 1, "sdcv is asked once")

-- The Rust sdcv: the variable is set for the one run only.
load_patch("Console version of Stardict, version 0.5.5\nurdu-base-forms: supported\n")
look("تکتے")
assert(#runs == 1 and runs[1].env == "1" and env.SDCV_URDU_BASE_FORMS == nil and asked == 1)
look("word")
assert(runs[1].env == nil)
fail = true
assert(not pcall(look, "تکتے") and env.SDCV_URDU_BASE_FORMS == nil, "the variable never stays set")
fail = false
ext_dir = true
assert(look("تکتے")[1].word == "تکنا" and #runs == 2 and runs[1].env == nil, "two folders: decide in Lua")
ext_dir = false

-- Against the real program: what it prints for --version is what the patch looks for.
io.popen = real_popen
local function version(prefix)
    local pipe = io.popen(prefix .. "'" .. sdcv .. "' --version")
    local text = pipe:read("*a")
    pipe:close()
    return text
end
assert(version("SDCV_URDU_BASE_FORMS=1 "):find("urdu-base-forms: supported", 1, true))
assert(version("") == "Console version of Stardict, version 0.5.5\n")
print("ok")
