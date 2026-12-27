local api, name = ...
local object = {}
local measure = setmetatable({}, { __index = object })
local meter = setmetatable({}, { __index = object })

local function section(kind, key)
    if key then return setmetatable({ name = key }, { __index = kind }) end
end

local function number_or(value, default)
    if value == nil then return default end
    return tonumber(value) or 0
end

local function lua_text(value)
    local kind = type(value)
    if kind == 'string' or kind == 'number' then return tostring(value) end
    return ''
end

local function lua_string(value)
    local kind = type(value)
    if kind == 'string' or kind == 'number' then return tostring(value) end
end

local function assign(setter, target, key, value)
    local option = lua_string(key)
    local text = lua_string(value)
    if option == nil or text == nil then return end
    if target ~= nil then setter(target, option, text)
    else setter(option, text) end
end

local function set(setter, target, ...)
    local count = select('#', ...)
    local values = { ... }
    if type(values[1]) == 'table' then
        for i = 1, count do
            local pair = values[i]
            if type(pair) == 'table' and type(pair[1]) == 'string' then
                assign(setter, target, pair[1], pair[2])
            end
        end
    else
        assign(setter, target, values[1], values[2])
    end
end

local function set_option(target, key, value) api.set_option(target, key, value) end
local function set_option_group(target, key, value) api.set_option_group(target, key, value) end

SKIN = {}
SELF = section(measure, name)

function SKIN:GetMeasure(key) return section(measure, api.find(lua_text(key), false)) end
function SKIN:GetMeter(key) return section(meter, api.find(lua_text(key), true)) end
function SKIN:GetVariable(key, default) return api.variable(lua_text(key)) or default end
function SKIN:SetVariable(...) set(api.set_variable, nil, ...) end
function SKIN:SetOption(target, ...) set(set_option, lua_text(target), ...) end
function SKIN:SetOptionGroup(target, ...) set(set_option_group, lua_text(target), ...) end
function SKIN:Bang(...) api.bang(...) end
function SKIN:ParseFormula(text)
    local value = api.formula(lua_text(text))
    if value == nil then value = tonumber(text) or 0 end
    return value
end
function SKIN:ReplaceVariables(text) return api.replace(lua_text(text)) end
function SKIN:MakePathAbsolute(path) return api.absolute(lua_text(path)) end
function SKIN:ReadTextFile(path) return api.read_text_file(path) end
function SKIN:WriteTextFile(path, text, encoding)
    return api.write_text_file(path, text, encoding)
end
function SKIN:MoveWindow(x, y) api.bang('!Move', number_or(x, 0), number_or(y, 0)) end
function SKIN:FadeWindow(from, to) api.fade(number_or(from, 0), number_or(to, 0)) end
function SKIN:GetX() return tonumber(api.variable('CURRENTCONFIGX')) or 0 end
function SKIN:GetY() return tonumber(api.variable('CURRENTCONFIGY')) or 0 end
function SKIN:GetW() return tonumber(api.variable('CURRENTCONFIGWIDTH')) or 0 end
function SKIN:GetH() return tonumber(api.variable('CURRENTCONFIGHEIGHT')) or 0 end

function object:GetName() return self.name end
function object:GetOption(key, ...)
    local count = select('#', ...)
    local default = select(1, ...)
    local replace = true
    if count >= 2 then replace = not not select(2, ...) end
    return api.option(self.name, lua_text(key), replace) or lua_text(default)
end
function object:GetNumberOption(key, default)
    local fallback = tonumber(default) or 0
    local raw = api.option(self.name, lua_text(key), true)
    if raw == nil then return fallback end
    return api.float(raw, fallback)
end
function object:SetOption(...) set(set_option, self.name, ...) end

function measure:GetValue() return api.number(self.name, 'value') end
function measure:GetStringValue(...)
    local count = select('#', ...)
    local values = { ... }
    local autoScale = count >= 1 and (tonumber(values[1]) or 0) or 0
    local scale = count >= 2 and (tonumber(values[2]) or 0) or 1
    local decimals = count >= 3 and (tonumber(values[3]) or 0) or 0
    local percentual = count >= 4 and not not values[4] or false
    return api.text(self.name, autoScale, scale, decimals, percentual)
end
function measure:GetMaxValue() return api.number(self.name, 'max') end
function measure:GetMinValue() return api.number(self.name, 'min') end
function measure:GetValueRange() return self:GetMaxValue() - self:GetMinValue() end
function measure:GetRelativeValue() return api.number(self.name, 'fraction') end
function measure:Enable() api.bang('!EnableMeasure', self.name) end
function measure:Disable() api.bang('!DisableMeasure', self.name) end

function meter:GetX(absolute) return api.bounds(self.name, 0, not not absolute) end
function meter:GetY(absolute) return api.bounds(self.name, 1, not not absolute) end
function meter:GetW() return api.bounds(self.name, 2, false) end
function meter:GetH() return api.bounds(self.name, 3, false) end
function meter:Hide() api.bang('!HideMeter', self.name) end
function meter:Show() api.bang('!ShowMeter', self.name) end
function meter:SetX(x) api.set_meter_position(self.name, 'x', number_or(x, 0)) end
function meter:SetY(y) api.set_meter_position(self.name, 'y', number_or(y, 0)) end
function meter:SetW(w) api.set_meter_size(self.name, 'w', number_or(w, 0)) end
function meter:SetH(h) api.set_meter_size(self.name, 'h', number_or(h, 0)) end
function meter:SetText(text) api.set_text(self.name, lua_text(text)) end

function dofile(path) return api.include(path) end

local handles = setmetatable({}, { __mode = 'k' })
local file = {}
local textEncoding = string.uclen and 'UTF-8-RAW' or 'ANSI'
function os.rename(from, to) return api.rename(from, to) end

io = {}

function io.open(path, mode)
    mode = mode or 'r'
    local binary = mode:match('^[rwa]b%+?$') ~= nil or mode:match('^[rwa]%+b$') ~= nil
    if binary then mode = mode:gsub('b', '') end
    if not mode:match('^[rwa]%+?$') then return nil, 'unsupported file mode' end
    local kind = mode:sub(1, 1)
    local append = kind == 'a'
    local data, encoding = '', nil
    if kind == 'r' then
        data, encoding = api.read_text_file(path, true, binary)
        if not data then return nil, encoding end
    end
    if mode ~= 'r' then
        local ok, err = api.write_text_file(path, '', textEncoding, kind ~= 'w', binary)
        if not ok then return nil, err end
        if append then
            data, encoding = api.read_text_file(path, true, binary)
            if not data then return nil, encoding end
        end
    end
    local handle = setmetatable({}, { __index = file })
    handles[handle] = {
        path = path, data = data, encoding = encoding or textEncoding, binary = binary,
        readable = kind == 'r' or #mode == 2, writable = mode ~= 'r',
        append = append, flushed = #data, pos = mode == 'a' and #data + 1 or 1,
    }
    return handle
end

function io.type(handle)
    local state = handles[handle]
    if state then return state.closed and 'closed file' or 'file' end
end

local function read_field(state, format)
    local pos, data = state.pos, state.data
    if format == '*a' or format == '*all' then
        state.pos = #data + 1
        return data:sub(pos)
    end
    if pos > #data then return nil end
    if format == '*n' then
        pos = data:match('^%s*()', pos)
        state.pos = pos
        local number = data:match('^[+-]?%d+%.?%d*', pos) or data:match('^[+-]?%.%d+', pos)
        if not number then return nil end
        local exponent = data:match('^[eE][+-]?%d+', pos + #number) or ''
        state.pos = pos + #number + #exponent
        return tonumber(number .. exponent)
    end
    if type(format) == 'number' and format >= 0 then
        state.pos = math.min(#data + 1, pos + math.floor(format))
        return data:sub(pos, state.pos - 1)
    end
    if format and format ~= '*l' then return nil, 'unsupported read format' end
    local last = data:find('\n', pos, true) or (#data + 1)
    state.pos = math.min(last + 1, #data + 1)
    return data:sub(pos, last - 1)
end

function file:read(...)
    local state = handles[self]
    if state.closed or not state.readable then return nil, 'file is not readable' end
    local count = select('#', ...)
    if count <= 1 then return read_field(state, ...) end
    local fields = {}
    for i = 1, count do
        fields[i] = read_field(state, select(i, ...))
        if fields[i] == nil then return unpack(fields, 1, i) end
    end
    return unpack(fields, 1, count)
end

function file:seek(whence, offset)
    local state = handles[self]
    if state.closed then return nil, 'closed file' end
    local base = ({set = 0, cur = state.pos - 1, ['end'] = #state.data})[whence or 'cur']
    if not base then return nil, 'invalid seek origin' end
    local position = base + (offset or 0)
    if position < 0 or position > 16777216 or position ~= math.floor(position) then
        return nil, 'invalid seek position'
    end
    state.pos = position + 1
    return position
end

function file:lines()
    return function() return self:read() end
end

function io.lines(path)
    local handle = assert(io.open(path))
    return function()
        local line = handle:read()
        if not line then handle:close() end
        return line
    end
end

function file:write(...)
    local state = handles[self]
    if state.closed or not state.writable then return nil, 'file is not writable' end
    local text = table.concat({...})
    if #text == 0 then return true end
    local pos = state.append and #state.data + 1 or state.pos
    local gap = math.max(0, pos - 1 - #state.data)
    state.data = state.data:sub(1, pos - 1) .. string.rep('\0', gap) .. text .. state.data:sub(pos + #text)
    state.pos = pos + #text
    state.dirty = true
    return true
end

function file:flush()
    local state = handles[self]
    if state.closed then return nil, 'closed file' end
    if state.dirty then
        local data = state.append and state.data:sub(state.flushed + 1) or state.data
        local ok, err = api.write_text_file(state.path, data, state.encoding, state.append, state.binary)
        if not ok then return nil, err end
        state.flushed = #state.data
        state.dirty = false
    end
    return true
end

function file:close()
    local ok, err = self:flush()
    if not ok then return nil, err end
    local state = handles[self]
    state.closed, state.data = true, nil
    return true
end
io.close = file.close

function print(...)
    local values = {}
    for i=1,select('#', ...) do values[i] = tostring(select(i, ...)) end
    api.log(table.concat(values, '    '))
end

MeterWindow = SKIN

tolua = {
    cast = function(value) return value end,
}
