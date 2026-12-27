--[[ 2-lookup-fallback.lua: dictionary lookup tries the base form when a word is not found.

What it does
  The Urdu dictionary lists base forms (تکنا, مرحلہ, جواب) but you tap the form written in the book (تکتے, مرحلے, بےجواب).
  When the lookup of the tapped word finds nothing, likely base forms of it are looked up, in order, and the first one
  that has an entry is shown. The popup then shows that base word as the headword. Tried, in order:
    1. the word without vowel marks (zabar, zer, pesh, shadda ...) and with Arabic-style letters turned into Urdu ones
    2. without the بے prefix
    3. verbs: stem + نا (تکتے, تکنے, تکا, تکی, تکیں ... -> تکنا)
    4. nouns: plural/oblique endings removed (ے -> ا / ہ, وں ؤں یں یاں یوں -> ا ہ ی or bare)
  It only applies after a miss, only for words containing Arabic-script letters, and never for a word that was found.

How it works
  Wraps ReaderDictionary:startSdcv, the function that runs sdcv and returns the result list. A miss is a single result
  marked `no_result`.
  * The Rust sdcv (rust/crates/sdcv) has these rules built in: the patch sets SDCV_URDU_BASE_FORMS=1 around the lookup,
    and the one sdcv run does the rest. `sdcv --version` says once whether it can.
  * With the original sdcv, or when there is a second dictionary folder (data/dict_ext, searched by a separate run),
    all guesses go into one extra sdcv run and the first with results is shown.
  Any error: logged with "[lookup-fallback]" and the original result is returned.

How to turn it off
  Delete this file (koreader/patches/2-lookup-fallback.lua) and restart KOReader.
--]]

local TAG = "[lookup-fallback]"
local logger = require("logger")
local function warn(...) pcall(logger.warn, TAG, ...) end

local MAX_TRIES = 14

local function ends(s, suffix) return #s > #suffix and s:sub(-#suffix) == suffix end
local function chop(s, suffix) return s:sub(1, #s - #suffix) end

-- Letters written the Arabic way, mapped to the Urdu letter the dictionary uses.
local LETTERS = { [0x064A] = "ی", [0x0649] = "ی", [0x0643] = "ک", [0x0647] = "ہ", [0x06C0] = "ہ", [0x0629] = "ہ",
                  [0x06C3] = "ہ" }

local function codepoint(ch)
    local b1, b2, b3 = ch:byte(1, 3)
    if not b2 then return b1 end
    if not b3 then return (b1 - 0xC0) * 64 + (b2 - 0x80) end
    return (b1 - 0xE0) * 4096 + (b2 - 0x80) * 64 + (b3 - 0x80)
end

-- UTF-8 aware: drops vowel marks (064B-065F, 0670), tatweel, zero-width joiners; unifies Arabic/Urdu letters.
local function clean_spelling(word)
    local out = {}
    for ch in word:gmatch("[%z\1-\127\194-\244][\128-\191]*") do
        local cp = codepoint(ch)
        if not ((cp >= 0x064B and cp <= 0x065F) or cp == 0x0670 or cp == 0x0640 or cp == 0x200C or cp == 0x200D) then
            table.insert(out, LETTERS[cp] or ch)
        end
    end
    return table.concat(out)
end

-- Pure: returns the list of base-form candidates for `word` (never contains `word`).
local function candidates(word)
    local out, seen = {}, { [word] = true }
    local function add(w)
        if w and w ~= "" and not seen[w] and #w >= 4 then -- at least two letters (2 bytes each)
            seen[w] = true
            table.insert(out, w)
        end
    end

    -- 1. clean spelling: drop marks, unify letters, drop tatweel and zero-width joiners
    local clean = clean_spelling(word)
    add(clean)

    local bases = { clean }
    -- 2. prefix بے
    for _, p in ipairs({ "بے", "بی" }) do
        if clean:sub(1, #p) == p and #clean > #p + 4 then
            local rest = clean:sub(#p + 1)
            add(rest)
            table.insert(bases, rest)
        end
    end

    for _, w in ipairs(bases) do
        -- 3. verb endings -> stem + نا
        for _, e in ipairs({ "تے", "تی", "تا", "تیں", "نے", "نی", "نا", "یں", "ئیں", "ئے", "ئی", "یا", "ایا", "یے" }) do
            if ends(w, e) then
                local stem = chop(w, e)
                add(stem .. "نا")
                if e == "یا" or e == "ایا" then add(stem .. "انا") end
                if e == "ئے" or e == "ئی" or e == "ئیں" then add(stem .. "نا") add(stem .. "ا" .. "نا") end
            end
        end
        -- 4. noun endings
        for _, e in ipairs({ "وں", "ؤں", "یاں", "یوں", "یں" }) do
            if ends(w, e) then
                local stem = chop(w, e)
                add(stem)
                if e == "یاں" or e == "یوں" or e == "یں" then add(stem .. "ی") end
                add(stem .. "ا")
                add(stem .. "ہ")
                add(stem .. "ی")
            end
        end
        if ends(w, "ے") then
            local stem = chop(w, "ے")
            add(stem .. "ا") add(stem .. "ہ") add(stem)
        end
        if ends(w, "ی") then add(chop(w, "ی") .. "ا") add(chop(w, "ی")) end
        if ends(w, "ا") then add(chop(w, "ا")) end
        if ends(w, "ں") then add(chop(w, "ں")) end
    end
    return out
end

-- Arabic script (U+0600-U+06FF) is, in UTF-8, a lead byte D8-DB and one more byte.
local function has_arabic(word) return word:find("[\216-\219][\128-\191]") ~= nil end

local VARIABLE = "SDCV_URDU_BASE_FORMS"

local ok, err = pcall(function()
    local ReaderDictionary = require("apps/reader/modules/readerdictionary")
    if ReaderDictionary._lookup_fallback_patched then return end
    if type(ReaderDictionary.startSdcv) ~= "function" then error("startSdcv missing") end

    -- Asks the sdcv that KOReader runs, once. The original prints only its version.
    local supported
    local function sdcv_has_base_forms()
        if supported == nil then
            supported = false
            local ran, res = pcall(function()
                require("ffi/posix_h") -- declares setenv
                local program = "./sdcv"
                local Device = require("device")
                if Device.isAndroid and Device:isAndroid() then
                    program = require("android").nativeLibraryDir .. "/libsdcv.so"
                end
                local pipe = io.popen(VARIABLE .. "=1 '" .. program .. "' --version 2>/dev/null")
                local out = pipe:read("*a")
                pipe:close()
                return out:find("urdu-base-forms: supported", 1, true) ~= nil
            end)
            if ran then supported = res else warn("cannot ask sdcv:", res) end
        end
        return supported
    end

    -- Each data folder gets its own sdcv run, so a miss in one says nothing about the other.
    local function single_run(self)
        local lfs = require("libs/libkoreader-lfs")
        return not (self.data_dir and lfs.attributes(self.data_dir .. "_ext", "mode") == "directory")
    end

    local orig = ReaderDictionary.startSdcv

    -- The lookup with sdcv told to try the guesses itself. An error from it is passed on unchanged.
    local function lookup_in_sdcv(self, word, ...)
        local ffi = require("ffi")
        ffi.C.setenv(VARIABLE, "1", 1)
        local ran, res = pcall(orig, self, word, ...)
        ffi.C.unsetenv(VARIABLE)
        if not ran then error(res, 0) end
        return res
    end

    -- One extra run for all guesses; returns the results of the first guess that has some.
    local function look_up_guesses(self, word, results, dict_names, fuzzy_search)
        if not (results[1] and results[1].no_result) or results.lookup_cancelled then return nil end
        local guesses = candidates(word)
        for i = #guesses, MAX_TRIES + 1, -1 do guesses[i] = nil end
        if #guesses == 0 then return nil end
        local cancelled, per_guess = self:rawSdcv(guesses, dict_names, fuzzy_search, self.lookup_progress_msg or false)
        if cancelled then
            -- Let KOReader treat the whole lookup as cancelled.
            results.lookup_cancelled = true
            return nil
        end
        for i, guess in ipairs(guesses) do
            local found = per_guess and per_guess[i]
            if found and found[1] then
                logger.dbg(TAG, word, "->", guess)
                local unique, seen = {}, {}
                for _, r in ipairs(found) do
                    local key = r.dict .. r.word .. r.definition
                    if not seen[key] then
                        seen[key] = true
                        table.insert(unique, r)
                    end
                end
                return unique
            end
        end
        return nil
    end

    ReaderDictionary.startSdcv = function(self, word, dict_names, fuzzy_search, ...)
        local checked, arabic = pcall(function() return type(word) == "string" and has_arabic(word) end)
        if not (checked and arabic) then return orig(self, word, dict_names, fuzzy_search, ...) end

        local asked, in_sdcv = pcall(function() return sdcv_has_base_forms() and single_run(self) end)
        if asked and in_sdcv then return lookup_in_sdcv(self, word, dict_names, fuzzy_search, ...) end

        local results = orig(self, word, dict_names, fuzzy_search, ...)
        local ran, res = pcall(look_up_guesses, self, word, results, dict_names, fuzzy_search)
        if not ran then warn("fallback failed:", res) return results end
        return res or results
    end
    ReaderDictionary._lookup_fallback_patched = true
    ReaderDictionary._lookup_fallback_candidates = candidates
end)
if not ok then warn("not applied:", err) end
