--[[ koreader-native.lua: loads libkoreader_native, the Rust library, from this file's directory.

Every function here returns nil when the library cannot answer, and the caller then runs the Lua it
replaces. A library that does not load is not tried again, and each kind of failure is logged once.

The name has no number in front, so KOReader does not run this file as a patch by itself.
--]]

if package.loaded.koreader_native then return package.loaded.koreader_native end

local ffi = require("ffi")
local logger = require("logger")

local TAG = "[koreader-native]"
-- Must match rust/crates/native-ffi/src/lib.rs.
local ABI_VERSION = 1
local UNREADABLE = -3
local OUT_SIZE = 64 * 1024

local DIR = debug.getinfo(1, "S").source:match("^@(.*/)") or "./"
local PATH = DIR .. (ffi.os == "OSX" and "libkoreader_native.dylib" or "libkoreader_native.so")

local Native = { available = false }
local logged = {}

local function logOnce(key, ...)
    if logged[key] then return end
    logged[key] = true
    pcall(logger.warn, TAG, ...)
end

-- A shared object that was cut short can kill KOReader with SIGBUS inside dlopen, which pcall cannot
-- catch. The section table is the last thing in the file, so it tells whether the end is missing.
function Native.checkElf(path)
    local file = io.open(path, "rb")
    if not file then return "not found" end
    local header = file:read(52)
    local size = file:seek("end")
    file:close()
    if not header or #header < 52 or header:sub(1, 4) ~= "\127ELF" then return "not an ELF file" end
    local function u16(at)
        local low, high = header:byte(at + 1, at + 2)
        return low + high * 0x100
    end
    local function u32(at) return u16(at) + u16(at + 2) * 0x10000 end
    local ELF32, ARM = 1, 40
    if header:byte(5) ~= ELF32 or u16(18) ~= ARM then return "built for another processor" end
    local section_size, section_count = u16(46), u16(48)
    if section_count == 0 or not size or size < u32(32) + section_size * section_count then
        return "truncated"
    end
end

local function load()
    if ffi.arch == "arm" then
        local problem = Native.checkElf(PATH)
        if problem then error(PATH .. " is " .. problem, 0) end
    end
    ffi.cdef[[
    int32_t kn_abi_version(void);
    int32_t kn_partial_md5(const char *path, size_t path_len, uint8_t *out, size_t out_len);
    int32_t kn_fold(const char *text, size_t text_len, int32_t case_sensitive, uint8_t *out, size_t out_len);
    int32_t kn_glob_match(const char *text, size_t text_len, const char *pattern, size_t pattern_len);
    ]]
    local lib = ffi.load(PATH)
    local version = lib.kn_abi_version()
    if version ~= ABI_VERSION then
        error("ABI version " .. tostring(version) .. ", expected " .. ABI_VERSION, 0)
    end
    return lib
end

local ok, lib = pcall(load)
if ok then
    Native.available = true
else
    logOnce("load", "not used, the Lua runs instead:", lib)
    lib = nil
end

local digest_buffer, fold_buffer

-- Runs one call into the library. Returns its result if it is not an error code.
local function call(name, run, ...)
    if not lib then return end
    local ran, result = pcall(run, ...)
    if ran and result >= 0 then return result end
    if ran and result == UNREADABLE then return end
    logOnce(name, name, "failed, the Lua runs instead:", result)
end

local function partialMD5(path)
    digest_buffer = digest_buffer or ffi.new("uint8_t[32]")
    return lib.kn_partial_md5(path, #path, digest_buffer, 32)
end

local function fold(text, case_sensitive)
    fold_buffer = fold_buffer or ffi.new("uint8_t[?]", OUT_SIZE)
    return lib.kn_fold(text, #text, case_sensitive and 1 or 0, fold_buffer, OUT_SIZE)
end

local function globMatch(text, pattern)
    return lib.kn_glob_match(text, #text, pattern, #pattern)
end

function Native.partialMD5(path)
    if call("partialMD5", partialMD5, path) then return ffi.string(digest_buffer, 32) end
end

function Native.fold(text, case_sensitive)
    local length = call("fold", fold, text, case_sensitive)
    if length then return ffi.string(fold_buffer, length) end
end

-- `pattern` is the folded query itself, not a Lua pattern.
function Native.matches(text, pattern)
    local found = call("match", globMatch, text, pattern)
    if found then return found == 1 end
end

package.loaded.koreader_native = Native
return Native
