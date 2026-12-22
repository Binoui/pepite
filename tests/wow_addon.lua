local now, server = 0, 1797800000
local zone, map, area = "Durotar", 1, "none"
local hidden = {}
local winner, bars, icon
local events, frame
local output = print
SlashCmdList = {}
DUEL_WINNER_KNOCKOUT = "%1$s has defeated %2$s in a duel."
DUEL_WINNER_RETREAT = "%2$s has fled from %1$s in a duel."
function print() end
function GetTime() return now end
function GetTimePreciseSec() return now end
function GetServerTime() return server end
function UnitName() return "Ember", "Flame" end
function issecretvalue(value) return value == hidden end
function GetInstanceInfo() return zone, area, nil, nil, nil, nil, nil, map end
function GetRealZoneText() return zone end
function GetBattlefieldWinner() return winner end
function GetBattlefieldInstanceRunTime() return 600000 end
function GetNumBattlefieldScores() return 3 end
function GetBattlefieldScore(i)
    if i == 1 then return hidden end
    if i == 2 then return "Ember Frost", 99, 99, 99, nil, 1 end
    return "Ember Flame-Realm", 2, 8, 1, nil, 0, nil, nil, nil, nil, 7123, hidden
end
C_UIWidgetManager = {
    GetDoubleStatusBarWidgetVisualizationInfo = function() return bars end,
    GetIconAndTextWidgetVisualizationInfo = function() return icon end,
}
function CreateFrame()
    events = {}
    frame = {
        RegisterEvent = function(_, event) events[event] = true end,
        SetScript = function(self, name, callback) self[name] = callback end,
    }
    return frame
end

local function fire(event, arg)
    assert(events[event], event)
    frame:OnEvent(event, arg)
end

local function login()
    dofile("addon/Pepite/Pepite.lua")
    fire("PLAYER_LOGIN")
    fire("PLAYER_ENTERING_WORLD")
end

login()
now = 0.125
SlashCmdList.PEPITE('tag  privé|"\\%')
PepiteTag()
assert(#PepiteEvents == 2 and PepiteEvents[1]:find("privé%7C%22%5C%25", 1, true))
now = 1.5
fire("CHAT_MSG_SYSTEM", hidden)
fire("CHAT_MSG_SYSTEM", "Unrelated message")
fire("CHAT_MSG_SYSTEM", "Ash has defeated Snow in a duel.")
fire("CHAT_MSG_BG_SYSTEM_HORDE", "Ash captured the Alliance Flag!")
assert(#PepiteEvents == 2)
fire("CHAT_MSG_SYSTEM", "|cffabcdef|Hplayer:Ember:1|h[Ember Flame]|h|r has defeated Ash-Realm in a duel.")
assert(PepiteEvents[3]:match("|duel_win|Ember|Ash$"))
now = 3
fire("CHAT_MSG_SYSTEM", "Ember has fled from Ash in a duel.")
assert(PepiteEvents[4]:match("|duel_win|Ash|Ember$"))

zone, map, area = "Warsong Gulch", 489, "pvp"
now = 5
fire("PLAYER_ENTERING_WORLD")
fire("UPDATE_BATTLEFIELD_SCORE")
fire("CHAT_MSG_BG_SYSTEM_HORDE", "The Horde has captured the flag!")
fire("CHAT_MSG_BG_SYSTEM_HORDE", "The Horde captured the Alliance Flag!")
fire("CHAT_MSG_BG_SYSTEM_ALLIANCE", hidden)
bars = {shownState = 1, leftBarMax = 3, rightBarMax = 3, leftBarValue = 0, rightBarValue = 1}
fire("UPDATE_UI_WIDGET", {widgetID = 42})
assert(#PepiteEvents == 4)
now = 9
fire("CHAT_MSG_BG_SYSTEM_HORDE", "Ash-Realm captured the Alliance Flag!")
bars.rightBarValue = 2
fire("UPDATE_UI_WIDGET", {widgetID = 42})
fire("UPDATE_UI_WIDGET", {widgetID = 42})
assert(#PepiteEvents == 6 and PepiteEvents[6]:match("|score_change|Horde|1|2$"))
now = 20
fire("UPDATE_BATTLEFIELD_SCORE")
winner = 0
fire("PVP_MATCH_COMPLETE", winner)
fire("UPDATE_BATTLEFIELD_SCORE")
assert(#PepiteEvents == 7 and PepiteEvents[7]:match("|match|15000|win|2|1|8|7123|$"))
server = server + 40
login()
PepiteTag()
assert(#PepiteEvents == 8 and PepiteEvents[8]:match("^1|1797800040|2|1|0|"))

output("PepiteRun = " .. PepiteRun)
output("PepiteEvents = {")
for i, line in ipairs(PepiteEvents) do
    output(string.format('    "%s", -- [%d]', line, i))
end
output("}")

bars = nil
icon = {state = 1, text = "Alliance: 1/3"}
fire("UPDATE_UI_WIDGET", {widgetID = 44})
icon.text = "Alliance: 2/3"
fire("UPDATE_UI_WIDGET", {widgetID = 44})
assert(PepiteEvents[9]:match("|score_change|Alliance|1|2$"))
now = 25
GetNumBattlefieldScores = nil
function UnitGUID() return "private" end
C_PvP = {GetScoreInfoByPlayerGuid = function() return hidden end}
fire("PVP_MATCH_COMPLETE", 1)
assert(#PepiteEvents == 9)
C_PvP = {GetScoreInfoByPlayerGuid = function() return {faction = 0, deaths = 2, killingBlows = 0} end}
fire("UPDATE_BATTLEFIELD_SCORE")
assert(#PepiteEvents == 10 and PepiteEvents[10]:match("|match|5000|loss|0|2|||$"))
function UnitName() return "Ember Flame" end
login()
fire("CHAT_MSG_SYSTEM", "Ember Flame has defeated Ash Snow in a duel.")
assert(PepiteEvents[11]:match("|Ember|489|Warsong Gulch|duel_win|Ember|Ash$"))
fire("CHAT_MSG_BG_SYSTEM_HORDE", "Ember Flame a capturé le drapeau Alliance !")
assert(PepiteEvents[12]:match("|flag_capture|Ember|Alliance$"))
fire("UPDATE_UI_WIDGET", {widgetID = hidden})
assert(#PepiteEvents == 12)
GetServerTime = nil
function time() return 1797800090 end
login()
PepiteTag()
assert(PepiteEvents[13]:match("^1|1797800090|4|1|0|Ember|"))
for i = 1, 2100 do PepiteTag() end
assert(#PepiteEvents == 2048 and PepiteEvents[1]:match("|tag|$"))
time = nil
local last = PepiteEvents[2048]
login()
PepiteTag("unplaced")
assert(PepiteEvents[2048] == last)
assert(not frame.OnUpdate)

PepiteEvents, PepiteRun = {}, 0
local wall, precise = 1797936163, 100
function time() return wall end
function GetServerTime() return server end
function GetTimePreciseSec() return precise end
now = 96.472
login()
precise = 100.125
PepiteTag()
assert(PepiteEvents[1]:match("^1|1797936163|1|1|125|"), PepiteEvents[1])

local function update(seconds, dt)
    now, precise = seconds, seconds
    if frame.OnUpdate then frame:OnUpdate(dt) end
end

wall = wall + 4
update(104.7, 4.7)
wall = wall + 1
update(104.9, 0.2)
update(105.78, 0.88)
wall = wall + 1
update(105.79, 0.01)
assert(not frame.OnUpdate)
assert(PepiteEvents[1]:match("^1|1797936163|1|1|340|"), PepiteEvents[1])
wall, precise = wall + 15, 108
fire("PVP_MATCH_COMPLETE", 1)
assert(PepiteEvents[2]:match("^1|1797936163|1|2|8215|Ember|489|Warsong Gulch|match|8000|loss|"), PepiteEvents[2])
precise = 2599.351
PepiteTag()
assert(PepiteEvents[3]:match("^1|1797936163|1|3|2499566|"), PepiteEvents[3])

GetTimePreciseSec, time = nil, nil
now, server = 50, 1797800000
login()
PepiteTag()
assert(PepiteEvents[4]:match("^1|1797800000|2|1|0|"))
local previousRun = PepiteEvents[3]
server = server + 2
update(55.5, 2)
now = 55.625
PepiteTag()
assert(PepiteEvents[5]:match("^1|1797800000|2|2|2125|"), PepiteEvents[5])
update(56.24, 0.74)
server = server + 1
update(56.26, 0.02)
PepiteTag()
assert(PepiteEvents[6]:match("^1|1797800000|2|3|3010|"), PepiteEvents[6])
assert(PepiteEvents[3] == previousRun)
assert(not frame.OnUpdate)

function GetTimePreciseSec() return hidden end
function time() return hidden end
login()
for i = 1, 100 do update(56.26 + i / 10, 0.1) end
assert(not frame.OnUpdate)
PepiteTag()
assert(PepiteEvents[7]:match("^1|1797800003|3|1|%d+|"), PepiteEvents[7])

GetTimePreciseSec, time = nil, nil
now, server = 50, 1797800100
login()
server = server + 2
update(55.5, 2)
update(56.24, 0.74)
server = server + 1
update(56.26, 0.02)
fire("PVP_MATCH_COMPLETE", 1)
assert(PepiteEvents[8]:match("|3010|Ember|489|Warsong Gulch|match|2760|loss|"), PepiteEvents[8])

function GetTimePreciseSec() return precise end
precise, server = 100, 1797800200
login()
server = server + 2
update(101.950, 1.950)
server = server + 1
update(102.017, 0.067)
PepiteTag()
local tagMs = tonumber(PepiteEvents[9]:match("^1|1797800200|5|1|(%d+)|"))
assert(tagMs and tagMs >= 3000 and tagMs <= 3016, PepiteEvents[9])

precise, server = 100, 1797800300
login()
server = server + 2
update(101.984, 1.984)
server = server + 1
update(102.0003, 0.0163)
PepiteTag()
assert(PepiteEvents[10]:match("^1|1797800300|6|1|3000|"), PepiteEvents[10])
