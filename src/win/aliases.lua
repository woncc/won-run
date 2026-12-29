function dofile(path) return assert(loadfile(path))() end
function GetWindowPosition(h) local x,y=GetWindowRect(h) return x,y end
function GetWindowSize(h) local _,_,w,h=GetWindowRect(h) return w,h end
local find=FindWindowEx
function FindWindowEx(p,c,t)
 if type(p)~='number' then t,c,p=c,p,0 end
 if not t then t,c=c,nil end
 return find(p,c,t)
end
function FindWindow(c,t) return FindWindowEx(0,c,t) end
KeyPress=EnterKey
ConfigGet=Config
ConfigSet=Config
message=MessageBox
shellExecute=ShellExecute
run=ShellExecute
keyPress=KeyPress
enterKey=EnterKey
enterText=EnterText
sleep=Sleep
addCommand=AddCommand
enableCommandKey=EnableCommandKey
disableCommandKey=DisableCommandKey
winGetTitle=WinGetTitle
winSetTitle=SetWindowText
setWindowText=SetWindowText
winMove=MoveWindow
setWindowPosition=MoveWindow
winResize=SetWindowSize
setWindowSize=SetWindowSize
getWindowSize=GetWindowSize
getWindowPosition=GetWindowPosition
winShow=WinShow
winHide=WinHide
winMinimize=WinMinimize
winMaximize=WinMaximize
winRestore=WinRestore
winClose=WinClose
closeWindow=WinClose
setTopMost=SetTopMost
showWindow=ShowWindow
getForegroundWindow=GetForegroundWindow
setForegroundWindow=SetForegroundWindow
isWindowMax=IsZoomed
isWindowMin=IsIconic
isWindowShown=IsWindowVisible
findWindow=FindWindow
findWindowEx=FindWindowEx
setClipboard=SetClipboardData
getClipboard=GetClipboardData
getMousePosition=GetCursorPos
setMousePosition=SetCursorPos
getCurrentDir=GetCurrentDirectory
getTempDir=GetTempPath
getHomeDir=GetHomeDir
getDesktopDir=GetDesktopDir
emptyRecycleBin=EmptyRecycleBin
SHEmptyRecycleBin=EmptyRecycleBin
configGet=ConfigGet
configSet=ConfigSet
config=Config
setTimer=SetTimer
clearTimer=ClearTimer
registerGesture=RegisterGesture
clearGesture=ClearGesture
