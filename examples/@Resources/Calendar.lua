local names = {
    'January', 'February', 'March', 'April', 'May', 'June',
    'July', 'August', 'September', 'October', 'November', 'December'
}
local lengths = { 31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31 }
local date, offset, last, title

local function leap(y)
    return y % 4 == 0 and (y % 100 ~= 0 or y % 400 == 0)
end

local function firstMondayIndex(year, month)
    local y = year - 1
    local days = 365*y + math.floor(y/4) - math.floor(y/100) + math.floor(y/400)
    for m = 1, month - 1 do days = days + lengths[m] end
    if month > 2 and leap(year) then days = days + 1 end
    return days % 7
end

function Initialize()
    date = SKIN:GetMeasure('Today')
    offset = 0
    SKIN:Bang('!HideMeter', 'Hint')
end

function Browse(step)
    offset = step == 0 and 0 or offset + step
end

function Update()
    local now = date:GetStringValue()
    local key = now .. '/' .. offset
    if last == key then return title end
    local y, m, d = now:match('^(%d+)%-(%d+)%-(%d+)$')
    if not y then return 'Calendar' end
    local index = tonumber(m) - 1 + offset
    local year = tonumber(y) + math.floor(index / 12)
    local month = index % 12 + 1
    local start = firstMondayIndex(year, month)
    local total = month == 2 and leap(year) and 29 or lengths[month]

    for row = 0, 5 do
        local cells = {}
        for col = 0, 6 do
            local day = row*7 + col - start + 1
            cells[col+1] = (day >= 1 and day <= total) and string.format('%2d', day) or '  '
        end
        SKIN:Bang('!SetOption', 'Week' .. (row+1), 'Text', table.concat(cells, '  '))
    end
    if offset == 0 then
        local cell = start + tonumber(d) - 1
        SKIN:Bang('!MoveMeter', math.floor(23 + (cell % 7) * 39.6), 93 + math.floor(cell / 7)*28, 'Marker')
        SKIN:Bang('!ShowMeter', 'Marker')
    else
        SKIN:Bang('!HideMeter', 'Marker')
    end
    SKIN:Bang('!SetOption', 'Jump', 'Text', 'Today    ' .. names[tonumber(m)] .. ' ' .. tonumber(d))
    last = key
    title = names[month] .. ' ' .. year
    return title
end
