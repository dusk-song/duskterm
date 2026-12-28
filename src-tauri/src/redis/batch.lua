local key, action = KEYS[1], ARGV[2]
local kind = redis.call('TYPE', key).ok
local aliases = {['ReJSON-RL'] = 'json', ['TSDB-TYPE'] = 'timeseries'}
kind = aliases[kind] or kind
if action == 'memory' then
    if kind == 'none' then return {kind, false} end
    return {kind, redis.call('MEMORY', 'USAGE', key, 'SAMPLES', 3)}
end
-- 确认窗口打开后，短字符串校验内容，集合校验数量。避免完整读取大对象。
local size_cmd = ({string='STRLEN',hash='HLEN',list='LLEN',set='SCARD',zset='ZCARD',stream='XLEN'})[kind]
local snapshot = kind
if size_cmd then
    local size = redis.call(size_cmd, key)
    snapshot = kind .. ':' .. size
    if kind == 'string' and size <= 65536 then snapshot = snapshot .. ':' .. redis.sha1hex(redis.call('GET', key)) end
end
if action == 'inspect' then return {snapshot, false} end
if kind ~= ARGV[1] or snapshot ~= ARGV[4] or kind == 'none' then return 'conflict' end
if action == 'delete' then
    return redis.call('UNLINK', key) == 1 and 'ok' or 'conflict'
end
if tonumber(ARGV[3]) == 0 then
    if redis.call('PTTL', key) == -1 then return 'ok' end
    return redis.call('PERSIST', key) == 1 and 'ok' or 'conflict'
end
return redis.call('PEXPIRE', key, ARGV[3]) == 1 and 'ok' or 'conflict'
