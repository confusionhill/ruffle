-- ============================================================================
-- Quest 2566: Nulgath (Larvae)
-- Map: elemental (private room)
--   1. Mana Energy for Nulgath (0/1)         -> r5 / Down
--   2. Charged Mana Energy for Nulgath (0/5) -> r3 / Up
-- ============================================================================

-- >>> CONFIGURE YOUR CLASS SKILLS & CONDITIONAL RULES HERE <<<
local SKILLS = { 1, 2, 3, 4 }      -- 0 = Auto Attack, 1-5 = class skills
local SKILL_DELAY_MS = 250          -- delay between skill checks
local SKILL_RULES = {
    -- Evaluated top-to-bottom before SKILLS rotation:
    -- when = "hp<=" | "hp>=" | "mp<=" | "mp>=" | "always" (value = 0 matches exact 0)
    -- Or use cond = function() return player.mp() == 0 end
    { slot = 3, when = "hp<=", value = 45, enabled = true },
    { slot = 5, when = "mp<=", value = 0,  enabled = false },
}

-- >>> FARM & DROP SETTINGS <<<
local QUEST_ID = 2566
local MAP_NAME = "elemental-99999"  -- private room (use "elemental" for public)

local MANA_CELL = "r5"
local MANA_PAD = "Down"
local CHARGED_CELL = "r3"
local CHARGED_PAD = "Up"

local TARGET_TURNINS = 0            -- set > 0 to stop after N turn-ins, 0 = infinite

local REWARD_WHITELIST = {
    "Unidentified 10",
    "Unidentified 13",
    "Tainted Gem",
    "Dark Crystal Shard",
    "Diamond of Nulgath",
    "Voucher of Nulgath",
    "Voucher of Nulgath (non-mem)",
    "Gem of Nulgath",
    "Totem of Nulgath",
    "Blood Gem of the Archfiend",
}

-- ============================================================================
-- Helpers
-- ============================================================================

local function totalCount(itemName)
    return inventory.count(itemName) + temp.count(itemName)
end

local function resolveCell(desired)
    local lowerDesired = string.lower(desired)
    for _, cell in ipairs(world.cells()) do
        if string.lower(cell) == lowerDesired then
            return cell
        end
    end
    return desired
end

local function ensureMap()
    local baseMap = string.lower(string.match(MAP_NAME, "^([^%-]+)") or MAP_NAME)
    if string.lower(player.map() or "") ~= baseMap then
        print("Joining " .. MAP_NAME .. "...")
        safeJoin(MAP_NAME, MANA_CELL, MANA_PAD)
        sleep(500)
    end
end

local function ensureCell(desiredCell, pad)
    ensureMap()
    local actualCell = resolveCell(desiredCell)
    if string.lower(player.cell() or "") ~= string.lower(actualCell) then
        combat.cancelAutoAttack()
        combat.cancelTarget()
        print("Jumping to " .. actualCell .. " (" .. pad .. ")...")
        player.jump(actualCell, pad)
        sleep(400)
    end
end

local function tryTurnIn()
    if not quests.canComplete(QUEST_ID) then
        return false
    end

    print("Quest " .. QUEST_ID .. " ready! Turning in...")
    combat.cancelAutoAttack()
    combat.cancelTarget()
    sleep(300)

    quests.complete(QUEST_ID)
    sleep(400)
    quests.accept(QUEST_ID)
    sleep(250)
    return true
end

local function fightOneCycle(skillCursor)
    if not combat.hasTarget() then
        if not combat.attack("*") then
            sleep(300)
            return skillCursor
        end
    end

    return castWithRules(SKILLS, SKILL_RULES, skillCursor)
end

-- ============================================================================
-- Main Entry
-- ============================================================================

print("Starting Quest 2566 (Nulgath Larvae) bot...")

settings.infiniteRange(true)
settings.enemyMagnet(true)

env.whitelistDrop("Mana Energy for Nulgath")
env.whitelistDrop("Charged Mana Energy for Nulgath")
for _, item in ipairs(REWARD_WHITELIST) do
    env.whitelistDrop(item)
end
env.enableDrops(true)

ensureMap()

quests.load(QUEST_ID, true)
sleep(400)
quests.accept(QUEST_ID)
sleep(250)

local skillCursor = 1
local totalTurnIns = 0

while true do
    if TARGET_TURNINS > 0 and totalTurnIns >= TARGET_TURNINS then
        print("Reached target turn-ins:", totalTurnIns)
        combat.cancelAutoAttack()
        combat.cancelTarget()
        break
    end

    if player.isLoaded() then
        ensureMap()

        if tryTurnIn() then
            totalTurnIns = totalTurnIns + 1
            print("Total Quest 2566 turn-ins:", totalTurnIns)
        else
            quests.accept(QUEST_ID)

            if totalCount("Mana Energy for Nulgath") < 1 then
                ensureCell(MANA_CELL, MANA_PAD)
            elseif totalCount("Charged Mana Energy for Nulgath") < 5 then
                ensureCell(CHARGED_CELL, CHARGED_PAD)
            end

            skillCursor = fightOneCycle(skillCursor)
        end
    end

    sleep(SKILL_DELAY_MS)
end

print("Bot finished.")
