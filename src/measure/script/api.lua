local api, name = ...
local object = {}
local measure = setmetatable({}, { __index = object })
local meter = setmetatable({}, { __index = object })

local function section(kind, key)
    if key then return setmetatable({ name = key }, { __index = kind }) end
end

local function set(command, target, key, value, ...)
    local function assign(k, v)
        if target then api.bang(command, target, k, v)
        else api.bang(command, k, v) end
    end
    if type(key) == 'table' then
        for _, pair in ipairs({ key, value, ... }) do assign(pair[1], pair[2]) end
    else
        assign(key, value)
    end
end

SKIN = {}
SELF = section(measure, name)

function SKIN:GetMeasure(key) return section(measure, api.find(key, false)) end
function SKIN:GetMeter(key) return section(meter, api.find(key, true)) end
function SKIN:GetVariable(key, default) return api.variable(key) or default end
function SKIN:SetVariable(...) set('!SetVariable', nil, ...) end
function SKIN:SetOption(target, ...) set('!SetOption', target, ...) end
function SKIN:SetOptionGroup(target, ...) set('!SetOptionGroup', target, ...) end
function SKIN:Bang(...) api.bang(...) end
function SKIN:ParseFormula(text) return api.formula(text) end
function SKIN:ReplaceVariables(text) return api.replace(text) end
function SKIN:MakePathAbsolute(path) return api.absolute(path) end
function SKIN:GetX() return tonumber(api.variable('CURRENTCONFIGX')) or 0 end
function SKIN:GetY() return tonumber(api.variable('CURRENTCONFIGY')) or 0 end
function SKIN:GetW() return tonumber(api.variable('CURRENTCONFIGWIDTH')) or 0 end
function SKIN:GetH() return tonumber(api.variable('CURRENTCONFIGHEIGHT')) or 0 end

function object:GetName() return self.name end
function object:GetOption(key, default, replace)
    return api.option(self.name, key, replace ~= false) or default or ''
end
function object:GetNumberOption(key, default)
    local raw = self:GetOption(key)
    return tonumber(raw) or api.formula(raw) or default or 0
end
function object:SetOption(...) set('!SetOption', self.name, ...) end

function measure:GetValue() return api.number(self.name, 'value') end
function measure:GetStringValue() return api.text(self.name) end
function measure:GetMaxValue() return api.number(self.name, 'max') end
function measure:GetMinValue() return api.number(self.name, 'min') end
function measure:GetValueRange() return self:GetMaxValue() - self:GetMinValue() end
function measure:GetRelativeValue() return api.number(self.name, 'fraction') end
function measure:Enable() api.bang('!EnableMeasure', self.name) end
function measure:Disable() api.bang('!DisableMeasure', self.name) end

function meter:GetX() return api.bounds(self.name, 0) end
function meter:GetY() return api.bounds(self.name, 1) end
function meter:GetW() return api.bounds(self.name, 2) end
function meter:GetH() return api.bounds(self.name, 3) end
function meter:Hide() api.bang('!HideMeter', self.name) end
function meter:Show() api.bang('!ShowMeter', self.name) end
function meter:SetX(x) api.bang('!MoveMeter', x, self:GetY(), self.name) end
function meter:SetY(y) api.bang('!MoveMeter', self:GetX(), y, self.name) end
function meter:SetW(w) self:SetOption('W', w) end
function meter:SetH(h) self:SetOption('H', h) end

function dofile(path) return api.include(path) end
function print(...)
    local values = {}
    for i=1,select('#', ...) do values[i] = tostring(select(i, ...)) end
    api.log(table.concat(values, '\t'))
end
