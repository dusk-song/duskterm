local key, path, expected, value = KEYS[1], ARGV[1], ARGV[2], ARGV[3]
local kind = redis.call('TYPE', key).ok
if kind ~= 'ReJSON-RL' and kind ~= 'json' then return 'conflict' end
if redis.call('JSON.GET', key, path) ~= expected then return 'conflict' end
if redis.call('JSON.SET', key, path, value, 'XX') then return 'ok' end
return 'conflict'
