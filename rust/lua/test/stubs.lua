-- Runs KOReader's own util.lua and utf8proc wrapper on a desktop LuaJIT. Environment:
--   KOREADER_FFI  directory holding KOReader's ffi/*.lua (the parent of `ffi`)
--   UTF8PROC_LIB  a build of utf8proc 2.11.3, the version KOReader ships
--   NATIVE_LIB    the library built for this machine
--   BETTER_SEARCH the path of 2-better-search.lua
local ffi = require("ffi")

local T = {}

function T.env(name)
    return assert(os.getenv(name), name .. " is not set")
end

local here = debug.getinfo(1, "S").source:match("^@(.*/)") or "./"
T.lua_dir = here .. "../"
T.repo = here .. "../../../"
package.path = T.env("KOREADER_FFI") .. "/?.lua;" .. package.path

T.log = {}
local function record(...)
    local parts = {}
    for i = 1, select("#", ...) do parts[i] = tostring((select(i, ...))) end
    T.log[#T.log + 1] = table.concat(parts, " ")
end
package.loaded.logger = { warn = record, info = record, dbg = function() end }

ffi.cdef[[void free(void *);]]
package.loaded["ffi/posix_h"] = true
package.loaded["ffi/loadlib"] = true
ffi.loadlib = function(name)
    assert(name == "utf8proc")
    return ffi.load(T.env("UTF8PROC_LIB"))
end
package.loaded["ffi/util"] = { template = function() end }
package.loaded["libs/libkoreader-lfs"] = {}
package.loaded.gettext = setmetatable({ pgettext = function() end }, {
    __call = function(_, s) return s end,
})

T.util = dofile(T.repo .. "frontend/util.lua")
package.loaded.util = T.util

-- A scratch directory laid out like koreader/patches/.
function T.patchesDir(library)
    local dir = os.tmpname()
    os.remove(dir)
    assert(os.execute("mkdir '" .. dir .. "'") == 0)
    for _, name in ipairs{ "koreader-native.lua", "2-native-md5.lua", "native-search.lua" } do
        assert(os.execute(("cp '%s%s' '%s/'"):format(T.lua_dir, name, dir)) == 0)
    end
    if library then
        local suffix = ffi.os == "OSX" and "dylib" or "so"
        assert(os.execute(("cp '%s' '%s/libkoreader_native.%s'"):format(library, dir, suffix)) == 0)
    end
    return dir .. "/"
end

function T.read(path)
    local file = assert(io.open(path, "rb"))
    local data = file:read("*a")
    file:close()
    return data
end

function T.write(path, data)
    local file = assert(io.open(path, "wb"))
    file:write(data)
    file:close()
end

function T.betterSearch()
    _G.BETTER_SEARCH_TEST = true
    local M = dofile(T.env("BETTER_SEARCH"))
    local Utf8Proc = require("ffi/utf8proc")
    -- As the patch's hookFileSearcher fills them in.
    M.nfc = Utf8Proc.normalize_NFC
    M.lower = T.util.stringLower
    M.fixutf8 = function(s) return T.util.fixUtf8(s, "?") end
    return M
end

return T
