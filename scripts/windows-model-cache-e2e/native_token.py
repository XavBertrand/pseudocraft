"""Fail-closed token qualification for the hosted synthetic cache harness."""
from __future__ import annotations

import ctypes as C
from ctypes import wintypes as W
import os

from run import Failure

_QUERY_LIMITED = 0x1000
_TOKEN_QUERY_DUPLICATE = 0x0008 | 0x0002
_INSUFFICIENT_BUFFER = 122


class _SidAndAttributes(C.Structure):
    _fields_ = [("sid", C.c_void_p), ("attributes", W.DWORD)]


def _api(dll, name, result, *args):
    function = getattr(dll, name)
    function.restype = result
    function.argtypes = args
    return function


def _token_description(pid):
    kernel = C.WinDLL("kernel32", use_last_error=True)
    advapi = C.WinDLL("advapi32", use_last_error=True)
    userenv = C.WinDLL("userenv", use_last_error=True)
    open_process = _api(kernel, "OpenProcess", W.HANDLE, W.DWORD, W.BOOL, W.DWORD)
    close = _api(kernel, "CloseHandle", W.BOOL, W.HANDLE)
    open_token = _api(advapi, "OpenProcessToken", W.BOOL, W.HANDLE, W.DWORD, C.POINTER(W.HANDLE))
    query = _api(advapi, "GetTokenInformation", W.BOOL, W.HANDLE, C.c_int, C.c_void_p,
                 W.DWORD, C.POINTER(W.DWORD))
    sid_len = _api(advapi, "GetLengthSid", W.DWORD, C.c_void_p)
    duplicate = _api(advapi, "DuplicateToken", W.BOOL, W.HANDLE, C.c_int, C.POINTER(W.HANDLE))
    well_known = _api(advapi, "CreateWellKnownSid", W.BOOL, C.c_int, C.c_void_p,
                      C.c_void_p, C.POINTER(W.DWORD))
    membership = _api(advapi, "CheckTokenMembership", W.BOOL, W.HANDLE, C.c_void_p, C.POINTER(W.BOOL))
    profile_dir = _api(userenv, "GetUserProfileDirectoryW", W.BOOL, W.HANDLE, W.LPWSTR, C.POINTER(W.DWORD))

    def checked(value):
        if not value:
            raise OSError(C.get_last_error())
        return value

    def info(token, category):
        needed = W.DWORD()
        if query(token, category, None, 0, C.byref(needed)) or C.get_last_error() != _INSUFFICIENT_BUFFER:
            raise OSError(C.get_last_error())
        output = C.create_string_buffer(needed.value)
        checked(query(token, category, output, len(output), C.byref(needed)))
        return output

    def sid_blob(pointer):
        size = checked(sid_len(pointer))
        return C.string_at(pointer, size)

    address = checked(open_process(_QUERY_LIMITED, False, pid))
    token, impersonation = W.HANDLE(), W.HANDLE()
    try:
        checked(open_token(address, _TOKEN_QUERY_DUPLICATE, C.byref(token)))
        raw_user = info(token, 1)
        raw_integrity = info(token, 25)
        elevation_value = W.DWORD()
        elevation_size = W.DWORD()
        checked(query(token, 20, C.byref(elevation_value), C.sizeof(elevation_value), C.byref(elevation_size)))
        if elevation_size.value != C.sizeof(elevation_value):
            raise OSError("unexpected TokenElevation size")
        user_sid = sid_blob(_SidAndAttributes.from_buffer(raw_user).sid)
        integrity_sid = sid_blob(_SidAndAttributes.from_buffer(raw_integrity).sid)
        elevation = bool(elevation_value.value)
        medium_sid = bytes.fromhex("010100000000001000200000")  # S-1-16-8192
        checked(duplicate(token, 2, C.byref(impersonation)))  # SecurityImpersonation
        admin_sid, sid_size = C.create_string_buffer(68), W.DWORD(68)
        checked(well_known(26, None, admin_sid, C.byref(sid_size)))  # WinBuiltinAdministratorsSid
        admin = W.BOOL()
        checked(membership(impersonation, admin_sid, C.byref(admin)))
        profile_size = W.DWORD()
        if profile_dir(token, None, C.byref(profile_size)) or C.get_last_error() != _INSUFFICIENT_BUFFER:
            raise OSError(C.get_last_error())
        profile = C.create_unicode_buffer(profile_size.value)
        checked(profile_dir(token, profile, C.byref(profile_size)))
        return user_sid, os.path.normcase(os.path.normpath(profile.value)), integrity_sid == medium_sid, elevation, bool(admin.value)
    finally:
        if impersonation:
            close(impersonation)
        if token:
            close(token)
        close(address)


def verify_medium_process(role, pid, expected=None):
    if role not in {"python", "edgedriver", "pseudocraft"}:
        raise ValueError("unapproved probe role")
    try:
        user, profile, medium, elevated, admin = _token_description(pid)
    except OSError:
        raise Failure("native token inspection failed: " + role) from None
    if not medium or elevated or admin:
        raise Failure("native token not standard Medium: " + role)
    if expected is not None and (user, profile) != expected:
        raise Failure("native process SID or profile mismatch: " + role)
    print("Verified same-user standard Medium token: " + role, flush=True)
    return user, profile
