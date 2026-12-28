local count = tonumber(ARGV[4]) or 256
local kind_filter = ARGV[3]
local aliases = {['ReJSON-RL'] = 'json', ['TSDB-TYPE'] = 'timeseries'}
local cursor = ARGV[1]
local budget = 262144
local collected = {}
local rounds = 0
-- Scan several bounded batches per request, especially when MATCH is sparse.
-- 一次脚本最多两轮；大范围搜索让出主线程后由客户端接续。
while rounds < 2 do
    local request = redis.call('SCAN', cursor, 'MATCH', ARGV[2], 'COUNT', count)
    local remaining = budget
    local keys = {}
    for _, key in ipairs(request[2]) do
        local type_reply = redis.pcall('TYPE', key)
        if type_reply.err and not string.find(type_reply.err, 'NOPERM', 1, true)
            and not string.find(type_reply.err, 'ACL failure', 1, true) then
            return type_reply
        end
        local kind = type_reply.ok
        kind = aliases[kind] or kind
        if kind and kind ~= 'none' and (kind_filter == '' or kind_filter == kind) then
            local preview = string.sub(key, 1, 8192)
            local identity = #preview < #key and redis.sha1hex(key) or ''
            remaining = remaining - #preview - #identity - 48
            if remaining < 0 then break end
            table.insert(keys, {preview, #key, kind, identity})
        end
    end

    if remaining < 0 then
        -- Return the last accepted cursor. The next request must retry this page.
        if rounds > 0 then return {cursor, collected} end
        if count == 1 then return redis.error_reply('VIEWLIMIT 请缩小键名搜索范围') end
        count = math.max(1, math.floor(count / 2))
    else
        budget = remaining
        for _, row in ipairs(keys) do table.insert(collected, row) end
        cursor = request[1]
        rounds = rounds + 1
        if cursor == '0' or #collected >= 512 then break end
        if #keys < count / 8 then count = math.min(512, count * 2) end
    end
end
return {cursor, collected}
