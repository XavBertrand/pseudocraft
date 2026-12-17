using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Security;
using System.Text;

public static class PseudoCraftStandardLaunch {
    [StructLayout(LayoutKind.Sequential)]
    private struct Startup {
        internal uint Size;
        internal IntPtr Reserved, Desktop, Title;
        internal uint X, Y, XSize, YSize, XCount, YCount, Fill, Flags;
        internal ushort Show, ReservedSize;
        internal IntPtr Reserved2, Input, Output, Error;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct ProcessInfo {
        internal IntPtr Process, Thread;
        internal uint ProcessId, ThreadId;
    }

    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, ExactSpelling = true, SetLastError = true)]
    private static extern bool CreateProcessWithLogonW(
        string user, string domain, IntPtr password, uint logonFlags, string application,
        StringBuilder command, uint creationFlags, IntPtr environment, string directory,
        ref Startup startup, out ProcessInfo process);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern uint WaitForSingleObject(IntPtr handle, uint milliseconds);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool GetExitCodeProcess(IntPtr handle, out uint exit);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool TerminateProcess(IntPtr handle, uint exit);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool CloseHandle(IntPtr handle);

    public static uint Run(string user, SecureString password, string program,
                           string arguments, string directory, uint timeout) {
        var startup = new Startup { Size = (uint)Marshal.SizeOf(typeof(Startup)) };
        var command = new StringBuilder("\"" + program + "\" " + arguments);
        var secret = Marshal.SecureStringToGlobalAllocUnicode(password);
        ProcessInfo process;
        try {
            // LOGON_WITH_PROFILE; let Windows create the target account's environment.
            if (!CreateProcessWithLogonW(user, ".", secret, 1, program, command, 0,
                                         IntPtr.Zero, directory, ref startup, out process))
                throw new Win32Exception(Marshal.GetLastWin32Error());
        } finally {
            Marshal.ZeroFreeGlobalAllocUnicode(secret);
        }
        try {
            var waited = WaitForSingleObject(process.Process, timeout);
            if (waited != 0) {
                var error = Marshal.GetLastWin32Error();
                if (!TerminateProcess(process.Process, 1))
                    throw new Win32Exception(Marshal.GetLastWin32Error());
                if (WaitForSingleObject(process.Process, 5000) != 0)
                    throw new InvalidOperationException("Synthetic probe process did not terminate.");
                if (waited == 0x102)
                    throw new TimeoutException("Synthetic probe process timed out.");
                throw new Win32Exception(error);
            }
            uint exit;
            if (!GetExitCodeProcess(process.Process, out exit))
                throw new Win32Exception(Marshal.GetLastWin32Error());
            return exit;
        } finally {
            CloseHandle(process.Thread);
            CloseHandle(process.Process);
        }
    }
}
