local key = KEYS[1]
local kind = redis.call('TYPE', key).ok
local start = ARGV[1]
local ttl = redis.call('PTTL', key)
local size = 0
local next_cursor = '0'
local value = ''
local entries = {}
if ARGV[2] == '1' then
    if kind == 'ReJSON-RL' then kind = 'json'
    elseif kind == 'TSDB-TYPE' then kind = 'timeseries' end
    return {kind, ttl, size, next_cursor, value, entries}
end
-- 普通集合按游标读取，无需确认。保留 RedisJSON 等整值读取前的内存检查。
local collection = kind == 'hash' or kind == 'set' or kind == 'list' or kind == 'zset'
if not collection and kind ~= 'none' and kind ~= 'string' and start == '0' and ARGV[3] ~= '1' then
    local usage = redis.pcall('MEMORY', 'USAGE', key, 'SAMPLES', 3)
    if type(usage) == 'number' and usage >= 8388608 then
        if kind == 'ReJSON-RL' then kind = 'json'
        elseif kind == 'TSDB-TYPE' then kind = 'timeseries' end
        return {kind, ttl, usage, 'large', '', {}}
    end
end
if kind == 'string' then
    -- 保留既有 GETRANGE 权限要求，-1 表示最后一个字节。
    value = redis.call('GETRANGE', key, 0, -1)
    size = #value
elseif collection then
    size = redis.call(({hash='HLEN', set='SCARD', list='LLEN', zset='ZCARD'})[kind], key)
    -- 只调整每次请求的成员数，绝不裁剪字段或值。MEMORY 被 ACL 禁用时仍能读取。
    local page = 128
    local usage = redis.pcall('MEMORY', 'USAGE', key, 'SAMPLES', 3)
    if type(usage) == 'number' and usage > 0 then
        page = math.max(1, math.min(page, math.floor(2097152 * size / usage)))
    end
    if kind == 'hash' or kind == 'set' then
        -- 紧凑编码可以忽略 COUNT，必须消费完整返回页。
        local result = redis.call(kind == 'hash' and 'HSCAN' or 'SSCAN', key, start, 'COUNT', page)
        next_cursor = result[1]
        if kind == 'hash' then
            for i = 1, #result[2], 2 do
                table.insert(entries, {result[2][i], result[2][i+1], ''})
            end
        else
            for _, data in ipairs(result[2]) do
                table.insert(entries, {'', data, ''})
            end
        end
    else
        local offset = tonumber(start)
        if not offset or offset > 4294967295 then return redis.error_reply('VIEWLIMIT 集合偏移超出范围') end
        local last = offset + page - 1
        if last + 1 < size then next_cursor = tostring(last+1) end
        if kind == 'list' then
            for _, data in ipairs(redis.call('LRANGE', key, offset, last)) do
                table.insert(entries, {'', data, ''})
            end
        else
            local values = redis.call('ZRANGE', key, offset, last, 'WITHSCORES')
            for i = 1, #values, 2 do
                table.insert(entries, {'', values[i], values[i+1]})
            end
        end
    end
elseif kind == 'stream' then
    size = redis.call('XLEN', key)
end
local aliases = {['ReJSON-RL'] = 'json', ['TSDB-TYPE'] = 'timeseries'}
kind = aliases[kind] or kind
return {kind, ttl, size, next_cursor, value, entries}
