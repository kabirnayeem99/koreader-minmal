--[[ 2-native-md5.lua: computes KOReader's book fingerprint (util.partialMD5) in Rust.

Needs koreader-native.lua and libkoreader_native.so beside it in koreader/patches/.
Falls back to the stock function whenever the library cannot answer.
How to remove it: delete this file and restart KOReader.
--]]

local logger = require("logger")

local ok, err = pcall(function()
    local dir = debug.getinfo(1, "S").source:match("^@(.*/)") or "./"
    local native = dofile(dir .. "koreader-native.lua")
    if not native.available then return end
    local util = require("util")
    local stock = util.partialMD5
    util.partialMD5 = function(filepath)
        if type(filepath) == "string" then
            local digest = native.partialMD5(filepath)
            if digest then return digest end
        end
        return stock(filepath)
    end
end)
if not ok then pcall(logger.warn, "[native-md5]", "not installed, stock behaviour kept:", err) end
