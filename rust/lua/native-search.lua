--[[ native-search.lua: opt-in Rust folding and matching for the file search of 2-better-search.lua.

Nothing runs until a patch asks for it, with the table that holds fold, buildPattern and matches:

    dofile(patches_dir .. "native-search.lua").install(M)

install returns true if the Rust is in use. Each function keeps the one it replaces as its fallback.
Needs koreader-native.lua and libkoreader_native.so beside it.
--]]

local ffi = require("ffi")
local logger = require("logger")

local TAG = "[native-search]"
-- The library folds with these tables; with another utf8proc its results would differ from the Lua.
local UNICODE_VERSION = "17.0.0"

local DIR = debug.getinfo(1, "S").source:match("^@(.*/)") or "./"

local function unicodeVersion()
    require("ffi/loadlib")
    ffi.cdef[[const char *utf8proc_unicode_version(void);]]
    return ffi.string(ffi.loadlib("utf8proc", "3").utf8proc_unicode_version())
end

local function install(M)
    local native = dofile(DIR .. "koreader-native.lua")
    if not native.available then return false end
    local version = unicodeVersion()
    if version ~= UNICODE_VERSION then
        logger.warn(TAG, "not used: KOReader has Unicode", version, "and the library", UNICODE_VERSION)
        return false
    end

    local fold, buildPattern, matches = M.fold, M.buildPattern, M.matches

    M.fold = function(s, case_sensitive)
        -- For ASCII the Lua is only s:lower(), which is cheaper than a call into the library.
        if type(s) == "string" and s:find("[\128-\255]") then
            local folded = native.fold(s, case_sensitive)
            if folded then return folded end
        end
        return fold(s, case_sensitive)
    end

    -- A pattern now carries the folded query for the library and the Lua pattern for the fallback.
    M.buildPattern = function(folded)
        return { query = folded, lua = buildPattern(folded) }
    end

    M.matches = function(folded_text, pattern)
        if type(folded_text) == "string" then
            local found = native.matches(folded_text, pattern.query)
            if found ~= nil then return found end
        end
        return matches(folded_text, pattern.lua)
    end
    return true
end

return {
    install = function(M)
        local ok, installed = pcall(install, M)
        if ok then return installed end
        pcall(logger.warn, TAG, "not installed, the Lua runs instead:", installed)
        return false
    end,
}
