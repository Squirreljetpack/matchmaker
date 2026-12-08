-- Refresh pi's extension packages and report the result in the picker.
--
-- Runs as an `ExecuteThen` payload: success continues into the following
-- `Reload`, a non-zero exit skips it. `proc.run` raises when the binary cannot
-- be spawned at all, so the call is wrapped.
local ok, r = pcall(proc.run, "pi", { "update", "--extensions" }, { env = { PI_OFFLINE = "0" } })

if ok and r.ok then
  toast("pi: extensions updated")
  return
end

local msg
if ok then
  msg = (r.stderr ~= "" and r.stderr) or (r.stdout ~= "" and r.stdout) or ("exit " .. tostring(r.code))
else
  msg = tostring(r)
end

-- keep the toast to one readable line; pi's stderr is usually multi-line
msg = msg:match("[^\r\n]+") or msg
toast("pi: extensions update failed: " .. msg)
os.exit(1)
