"""Best-effort read-only physical display evidence on Windows only."""
import os

def foreground_display(app_pids):
    if os.name!='nt' or not app_pids: return None
    import ctypes as c
    from ctypes import wintypes as w
    class MonitorInfo(c.Structure):
        _fields_=[('size',w.DWORD),('monitor',w.RECT),('work',w.RECT),('flags',w.DWORD),('device',w.WCHAR*32)]
    class DevMode(c.Structure):
        _fields_=[('device_name',w.WCHAR*32),('spec_version',w.WORD),('driver_version',w.WORD),
           ('size',w.WORD),('extra',w.WORD),('fields',w.DWORD),('choice',c.c_byte*16),
           ('color',w.SHORT),('duplex',w.SHORT),('y_res',w.SHORT),('tt_option',w.SHORT),('collate',w.SHORT),
           ('form_name',w.WCHAR*32),('log_pixels',w.WORD),('bits',w.DWORD),('width',w.DWORD),('height',w.DWORD),
           ('display_flags',w.DWORD),('frequency',w.DWORD),('icm_method',w.DWORD),('icm_intent',w.DWORD),
           ('media_type',w.DWORD),('dither',w.DWORD),('res1',w.DWORD),('res2',w.DWORD),
           ('pan_width',w.DWORD),('pan_height',w.DWORD)]
    if c.sizeof(DevMode)!=220 or DevMode.width.offset!=172:
        raise RuntimeError('Unexpected Windows DEVMODEW ABI')
    u=c.WinDLL('user32',use_last_error=True)
    u.GetForegroundWindow.restype=w.HWND
    u.GetWindowThreadProcessId.argtypes=(w.HWND,c.POINTER(w.DWORD))
    u.GetWindowThreadProcessId.restype=w.DWORD
    u.MonitorFromWindow.argtypes=(w.HWND,w.DWORD)
    u.MonitorFromWindow.restype=w.HMONITOR
    u.GetMonitorInfoW.argtypes=(w.HMONITOR,c.POINTER(MonitorInfo))
    u.GetMonitorInfoW.restype=w.BOOL
    u.EnumDisplaySettingsW.argtypes=(w.LPCWSTR,w.DWORD,c.POINTER(DevMode))
    u.EnumDisplaySettingsW.restype=w.BOOL
    window=u.GetForegroundWindow()
    owner=w.DWORD()
    if not window or not u.GetWindowThreadProcessId(window,c.byref(owner)) or owner.value not in app_pids:return None
    monitor=u.MonitorFromWindow(window,2)
    if not monitor:return None
    info=MonitorInfo();info.size=c.sizeof(info)
    if not u.GetMonitorInfoW(monitor,c.byref(info)):return None
    mode=DevMode();mode.size=c.sizeof(mode)
    if not u.EnumDisplaySettingsW(info.device,0xffffffff,c.byref(mode)) or not mode.width or not mode.height:return None
    return {'px':[mode.width,mode.height],'probe':'EnumDisplaySettingsW-current-monitor'}
