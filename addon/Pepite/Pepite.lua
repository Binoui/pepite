local wall, epoch, clock, started, offset
local player, fullName
local sequence = 0
local bg

local function readable(value)
    if not (issecretvalue and issecretvalue(value)) then return value end
end

local function elapsed()
    if not started then return ((readable(wall()) or epoch) - epoch) * 1000 end
    return math.floor((clock() - started) * 1000 + 0.5)
end

local function refineOffset(ms)
    offset = ms
    local function adjust(prefix, at)
        return prefix .. (tonumber(at) + ms)
    end
    for i = math.max(1, #PepiteEvents - sequence + 1), #PepiteEvents do
        PepiteEvents[i] = PepiteEvents[i]:gsub("^(%d+|%d+|%d+|%d+|)(%d+)", adjust)
    end
end

local function startClock(frame)
    wall = time
    epoch = wall and readable(wall())
    if not epoch then
        wall = GetServerTime
        epoch = wall and readable(wall())
    end
    if not epoch then return end

    clock = GetTimePreciseSec
    started = clock and readable(clock())
    local loginFrame
    if not started then clock, loginFrame = GetTime, GetTime() end
    offset = 0
    local previous, second, remaining
    frame:SetScript("OnUpdate", function(self, dt)
        local tick = readable(wall())
        remaining = remaining and remaining - dt or 3
        if remaining <= 0 or not tick or tick < epoch then
            return self:SetScript("OnUpdate", nil)
        end
        if not started then
            -- GetTime can still report a frame from before the loading screen at login.
            local current = clock()
            if current == loginFrame then return end
            started = current - (tick - epoch)
        end
        local now = elapsed()
        if previous and tick == second + 1 and dt <= 0.1 and now > previous and now - previous <= 100 then
            local boundary = (tick - epoch) * 1000
            local earliest = math.max(0, boundary - now)
            local latest = math.min(1000, boundary - previous)
            if earliest <= latest then refineOffset(math.floor((earliest + latest) / 2)) end
            return self:SetScript("OnUpdate", nil)
        end
        previous, second = now, tick
    end)
    return true
end

local function escape(value)
    return (tostring(value):gsub('[%%|"\\%c]', function(c)
        return string.format("%%%02X", c:byte())
    end))
end

local function save(at, kind, ...)
    local instance, area, _, _, _, _, _, map = GetInstanceInfo()
    local zone = area == "pvp" and instance or GetRealZoneText()
    sequence = sequence + 1
    local fields = {1, epoch, PepiteRun, sequence, at + offset, player, map or "", zone or "", kind, ...}
    for i, field in ipairs(fields) do fields[i] = escape(field) end
    PepiteEvents[#PepiteEvents + 1] = table.concat(fields, "|")
    if #PepiteEvents > 2048 then table.remove(PepiteEvents, 1) end
end

BINDING_HEADER_PEPITE = "Pépite"
BINDING_NAME_PEPITE_TAG = "Tag a play"

function PepiteTag(label)
    if not player then return end
    save(elapsed(), "tag", label or "")
    print("Pépite marked the play. WoW saves tags on /reload or logout.")
end

SLASH_PEPITE1 = "/pepite"
SlashCmdList.PEPITE = function(text)
    local command, label = text:match("^%s*(%S+)%s*(.-)%s*$")
    if command and command:lower() == "tag" then PepiteTag(label)
    else print("/pepite tag [label]") end
end

local function plain(text)
    return (text:gsub("|c%x%x%x%x%x%x%x%x", ""):gsub("|r", "")
                :gsub("|Hplayer:[^|]+|h(.-)|h", "%1"):gsub("%[([^%]]+)%]", "%1"))
end

local function short(name)
    return name:match("^([^%s%-]+)")
end

local function mine(name)
    local localName = name:match("^[^%-]+")
    return localName == player or localName == fullName
end

local function duelPattern(format, retreat)
    local first = format:match("%%([12])%$s")
    local pattern = format:gsub("%%[12]?%$?s", "\001")
    pattern = pattern:gsub("(%p)", "%%%1"):gsub("\001", "(.+)")
    return {pattern = "^" .. pattern .. "$", reverse = first == "2" or (not first and retreat)}
end

local duels = {
    duelPattern(DUEL_WINNER_KNOCKOUT or "%1$s has defeated %2$s in a duel"),
    duelPattern(DUEL_WINNER_RETREAT or "%2$s has fled from %1$s in a duel", true),
}

local function duel(text)
    for _, result in ipairs(duels) do
        local winner, loser = text:match(result.pattern)
        if winner and loser then
            if result.reverse then winner, loser = loser, winner end
            if mine(winner) ~= mine(loser) and short(winner) ~= short(loser) then
                save(elapsed(), "duel_win", short(winner), short(loser))
            end
            return
        end
    end
end

local function capture(text)
    local name, flag = text:match("^(.+) captured the (%a+) [Ff]lag!$")
    if not name then name, flag = text:match("^(.+) a capturé le drapeau (%a+)%s*!$") end
    if not name or not name:match("^%S+%s?%S*$") or (flag ~= "Alliance" and flag ~= "Horde") then return end
    if name == "The Horde" or name == "The Alliance" or name == "La Horde" or name == "L'Alliance" then return end
    save(elapsed(), "flag_capture", short(name), flag)
end

local function score(team, value)
    if not readable(value) or value < 0 or value > 3 then return end
    local before = bg[team]
    bg[team] = value
    if before and value > before then save(elapsed(), "score_change", team, before, value) end
end

local function widget(id)
    local ui = C_UIWidgetManager
    if not ui then return end
    local bars = ui.GetDoubleStatusBarWidgetVisualizationInfo and ui.GetDoubleStatusBarWidgetVisualizationInfo(id)
    if readable(bars) and readable(bars.shownState) == 1 and readable(bars.leftBarMax) == 3 and readable(bars.rightBarMax) == 3 then
        score("Alliance", bars.leftBarValue)
        score("Horde", bars.rightBarValue)
        return
    end
    local icon = ui.GetIconAndTextWidgetVisualizationInfo and ui.GetIconAndTextWidgetVisualizationInfo(id)
    if not readable(icon) or readable(icon.state) ~= 1 or not readable(icon.text) then return end
    local text = plain(icon.text)
    local value = tonumber(text:match("(%d+)%s*/%s*3%s*$"))
    local label = (text .. (readable(icon.textureKit) or "")):lower()
    local alliance = label:find("alliance", 1, true)
    local horde = label:find("horde", 1, true)
    if alliance and not horde then score("Alliance", value) end
    if horde and not alliance then score("Horde", value) end
end

local function personalScore()
    if C_PvP and C_PvP.GetScoreInfoByPlayerGuid then
        local guid = readable(UnitGUID("player"))
        local info = guid and C_PvP.GetScoreInfoByPlayerGuid(guid)
        if readable(info) then
            return info.faction, info.killingBlows, info.deaths, info.honorableKills, info.damageDone, info.healingDone
        end
    end
    if not GetNumBattlefieldScores or not GetBattlefieldScore then return end
    local row
    for i = 1, readable(GetNumBattlefieldScores()) or 0 do
        local name, kb, hk, deaths, _, side, _, _, _, _, damage, healing = GetBattlefieldScore(i)
        if readable(name) and mine(name) then
            if row then return end
            row = {side, kb, deaths, hk, damage, healing}
        end
    end
    if row then return unpack(row, 1, 6) end
end

local function finish(winner)
    if bg.saved then return end
    if not bg.ended then
        if winner ~= 0 and winner ~= 1 then return end
        bg.winner, bg.ended = winner, elapsed()
        local runtime = GetBattlefieldInstanceRunTime and GetBattlefieldInstanceRunTime()
        bg.duration = bg.ended - bg.entered
        if readable(runtime) and runtime > 0 then bg.duration = math.min(bg.duration, runtime) end
    end
    local side, kb, deaths, hk, damage, healing = personalScore()
    if not readable(side) or (side ~= 0 and side ~= 1) or bg.duration <= 0 then return end
    save(bg.ended, "match", bg.duration, side == bg.winner and "win" or "loss",
         readable(kb) or "", readable(deaths) or "", readable(hk) or "",
         readable(damage) or "", readable(healing) or "")
    bg.saved = true
end

local frame = CreateFrame("Frame")
for _, event in ipairs({
    "PLAYER_LOGIN", "PLAYER_ENTERING_WORLD", "CHAT_MSG_SYSTEM",
    "CHAT_MSG_BG_SYSTEM_ALLIANCE", "CHAT_MSG_BG_SYSTEM_HORDE", "CHAT_MSG_BG_SYSTEM_NEUTRAL",
    "UPDATE_BATTLEFIELD_SCORE",
}) do frame:RegisterEvent(event) end
for _, event in ipairs({"UPDATE_UI_WIDGET", "PVP_MATCH_COMPLETE"}) do
    pcall(frame.RegisterEvent, frame, event)
end

frame:SetScript("OnEvent", function(_, event, arg)
    if event == "PLAYER_LOGIN" then
        PepiteEvents = PepiteEvents or {}
        PepiteRun = (PepiteRun or 0) + 1
        if not startClock(frame) then
            print("Pépite could not read the clock. Tags and results are disabled.")
            return
        end
        local first, surname = UnitName("player")
        player = short(first)
        fullName = surname and first == player and first .. " " .. surname or first
    elseif not player then
        return
    elseif event == "PLAYER_ENTERING_WORLD" then
        local _, area, _, _, _, _, _, map = GetInstanceInfo()
        bg = area == "pvp" and {map = map, entered = elapsed()} or nil
    elseif event == "CHAT_MSG_SYSTEM" then
        if readable(arg) then duel(plain(arg)) end
    elseif bg then
        if event == "PVP_MATCH_COMPLETE" then
            finish(readable(arg))
        elseif event == "UPDATE_BATTLEFIELD_SCORE" then
            finish(GetBattlefieldWinner and readable(GetBattlefieldWinner()))
        elseif bg.map == 489 then
            if event == "UPDATE_UI_WIDGET" then
                if readable(arg) and readable(arg.widgetID) then widget(arg.widgetID) end
            elseif readable(arg) then capture(plain(arg)) end
        end
    end
end)
