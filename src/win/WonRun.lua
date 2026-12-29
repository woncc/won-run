local root = WONRUN_HOME .. "\\LuaEx\\"
if FileExists(root .. "base.lua") then dofile(root .. "base.lua") end
local files = ListDir(root .. "sample", "*.lua", -1) or {}
table.sort(files)
for _, file in ipairs(files) do
  if not file:sub(#root+1):find("[/\\]_") then
    local ok, err = pcall(dofile, file)
    if not ok then DbgLog(err) end
  end
end
