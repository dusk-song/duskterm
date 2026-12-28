local key, view, arg, start = KEYS[1], ARGV[1], ARGV[2], ARGV[3]
local kind = redis.call('TYPE', key).ok
local rows, cursor = {}, ''
local budget = 262144

local function cell(value, limit)
    if not value then value = '' end
    value = tostring(value)
    local preview = string.sub(value, 1, math.min(limit or 2048, budget))
    budget = budget - #preview
    return {preview, #value}
end

local function add(...)
    local row = {}
    for _, value in ipairs({...}) do table.insert(row, cell(value)) end
    table.insert(rows, row)
end

local function member(value, score)
    if value then
        -- 写入核实必须比较完整成员，不能复用流和模块的预览预算。
        table.insert(rows, {{value, #value}, cell(score or '')})
    end
end

if kind == 'none' then return {cursor, rows} end
if view == 'stream' and kind == 'stream' then
    local upper = start == '' and '+' or start
    local page = redis.call('XREVRANGE', key, upper, '-', 'COUNT', 18)
    local first = ARGV[4] == '1' and #page > 0 and page[1][1] == start and 2 or 1
    local last = math.min(first + 15, #page)
    for i = first, last do
        local id, fields = page[i][1], page[i][2]
        local row = {cell(id), cell(#fields / 2)}
        for j = 1, math.min(#fields, 64) do
            table.insert(row, cell(fields[j], 512))
        end
        table.insert(rows, row)
    end
    if last < #page then cursor = page[last][1] end
elseif view == 'stream_groups' and kind == 'stream' then
    local groups = redis.call('XINFO', 'GROUPS', key)
    for i = 1, math.min(#groups, 100) do
        local group = {}
        for j = 1, #groups[i], 2 do group[groups[i][j]] = groups[i][j + 1] end
        add(group.name, group.consumers, group.pending, group['last-delivered-id'], group.lag or '—')
    end
    if #groups > 100 then cursor = 'truncated' end
elseif view == 'json' and (kind == 'ReJSON-RL' or kind == 'json') then
    local json = redis.call('JSON.GET', key, arg)
    if json then table.insert(rows, {cell(json, 65536)}) end
elseif view == 'bitmap' and (kind == 'string' or kind == 'bitmap') then
    local offset = tonumber(arg)
    local data
    if kind == 'bitmap' then
        local bytes = {}
        for byte = offset, offset + 7 do
            local value = 0
            for bit = 0, 7 do value = value * 2 + redis.call('GETBIT', key, byte * 8 + bit) end
            table.insert(bytes, string.char(value))
        end
        data = table.concat(bytes)
    else
        data = redis.call('GETRANGE', key, offset, offset + 7)
    end
    table.insert(rows, {cell(data, 8)})
elseif view == 'hyperloglog' and kind == 'string' then
    -- The multi-key form computes the estimate without updating the stored cache.
    add(redis.call('PFCOUNT', key, key))
elseif view == 'geo' and kind == 'zset' then
    local point = redis.call('GEOPOS', key, arg)[1]
    if point then add(point[1], point[2]) end
elseif view == 'timeseries' and (kind == 'TSDB-TYPE' or kind == 'timeseries') then
    for _, point in ipairs(redis.call('TS.REVRANGE', key, '-', '+', 'COUNT', 32)) do
        add(point[1], point[2])
    end
elseif view == 'vectorset' and kind == 'vectorset' then
    add(redis.call('VCARD', key), redis.call('VDIM', key))
    if arg ~= '' then
        local vector = redis.call('VEMB', key, arg)
        if vector then
            local row = {cell(#vector)}
            for i = 1, math.min(#vector, 128) do table.insert(row, cell(vector[i])) end
            table.insert(rows, row)
        end
    end
elseif view == 'hash_field' and kind == 'hash' then
    member(redis.call('HGET', key, arg))
elseif view == 'list_index' and kind == 'list' then
    member(redis.call('LINDEX', key, arg))
elseif view == 'set_member' and kind == 'set' then
    if redis.call('SISMEMBER', key, arg) == 1 then member(arg) end
elseif view == 'zset_member' and kind == 'zset' then
    local score = redis.call('ZSCORE', key, arg)
    if score then member(arg, score) end
elseif string.find(view, '_member', 1, true) == nil and view ~= 'hash_field' and view ~= 'list_index' then
    return redis.error_reply('WRONGTYPE Redis inspection')
end
return {cursor, rows}
