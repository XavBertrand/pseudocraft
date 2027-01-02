using System;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using System.Threading;

namespace PseudoCraft.Prerequisites
{
    internal enum Notice { RolledBack, NotRestored }

    internal interface IRunningApplication { bool HasExited { get; } }

    // Everything the swap asks for besides files: the tests replace it.
    internal interface ILauncherHost
    {
        // Null when the application cannot be started.
        IRunningApplication Start(string executable, string folder);
        // The exit code of the prerequisite check, -1 when it gives none in time.
        int Probe(string checker);
        void Explain(string checker);
        void Wait(int milliseconds);
        long Milliseconds { get; }
        void Tell(Notice notice);
    }

    // Stops the launcher between two operations, as a power cut would. Only
    // the tests throw it, and nothing here catches it.
    internal sealed class Interruption : Exception { }

    // Swaps `_application` for the version staged in `_mise-a-jour`, and goes
    // back when that version does not start. Each step is a single rename,
    // write or removal, and any of them may be the last one before a power cut.
    //
    //   pret      a staged version, complete
    //   essai     the version being swapped in or tried
    //   lance     written just before the tried version is first opened
    //   confirme  written by that version once it runs: never go back after it
    //   refuse    a version which was refused or did not start
    internal sealed class Swap
    {
        private const int RenameWait = 10000, TrialWait = 60000, OtherLauncherWait = 70000;

        private readonly string root, application, executable, work;
        private readonly string ready, trial, launched, confirmed, refused, next, previous;
        private readonly ILauncherHost host;
        private readonly Action<string> done;
        private readonly int otherLauncherWait;
        private bool started;
        private Notice? notice;

        // `done` is told of each change made to the disk.
        internal Swap(string root, ILauncherHost host, Action<string> done = null,
            int otherLauncherWait = OtherLauncherWait)
        {
            this.root = root;
            this.host = host;
            this.done = done;
            this.otherLauncherWait = otherLauncherWait;
            application = Path.Combine(root, "_application");
            executable = Path.Combine(application, "PseudoCraft-TXT-EXPERIMENTAL.exe");
            work = Path.Combine(root, "_mise-a-jour");
            ready = Path.Combine(work, "pret");
            trial = Path.Combine(work, "essai");
            launched = Path.Combine(work, "lance");
            confirmed = Path.Combine(work, "confirme");
            refused = Path.Combine(work, "refuse");
            next = Path.Combine(work, "nouveau");
            previous = Path.Combine(work, "ancien");
        }

        // One launcher at a time for a folder.
        internal static string MutexName(string root)
        {
            string folder = Path.GetFullPath(root).TrimEnd('\\').ToUpperInvariant();
            using (var sha = SHA256.Create())
                return @"Local\PseudoCraft-" +
                    BitConverter.ToString(sha.ComputeHash(Encoding.UTF8.GetBytes(folder))).Replace("-", "");
        }

        // True when an application was started.
        internal bool Run()
        {
            Mutex mutex = null;
            bool held = false;
            try
            {
                try
                {
                    mutex = new Mutex(false, MutexName(root));
                    try { held = mutex.WaitOne(otherLauncherWait); }
                    catch (AbandonedMutexException) { held = true; }
                    // Another launcher is still at work: touch nothing.
                    if (!held) return Open() != null;
                    return Advance();
                }
                catch (Interruption) { throw; }
                // Whatever went wrong, a launcher which opens nothing is worse.
                catch (Exception) { return started || Fallback(); }
            }
            finally
            {
                if (held) mutex.ReleaseMutex();
                if (mutex != null) mutex.Dispose();
                // Shown once the mutex is free: a message may stay open for long.
                if (notice != null) host.Tell(notice.Value);
            }
        }

        private bool Advance()
        {
            if (!Plain(work) || (Directory.Exists(application) && IsLink(application)))
                return Open() != null;
            if (!Directory.Exists(application)) Recover();
            else if (File.Exists(ready)) Apply();
            // A swap which failed half way.
            if (!Directory.Exists(application)) Recover();
            if (File.Exists(trial)) return Try();
            return Open() != null;
        }

        private bool Fallback()
        {
            try
            {
                if (!Directory.Exists(application) && Plain(previous)) TryMove(previous, application);
            }
            catch (Interruption) { throw; }
            catch (Exception) { }
            return Open() != null;
        }

        // `_application` is missing: a swap or a return stopped between its two renames.
        private void Recover()
        {
            string version = Read(ready);
            if (version != null && Plain(next))
            {
                if (!File.Exists(trial)) Write(trial, version);
                if (TryMove(next, application))
                {
                    TryRemove(ready);
                    return;
                }
            }
            if (Plain(previous)) TryMove(previous, application);
        }

        private void Apply()
        {
            // The trial is written and `nouveau` is gone: only `pret` was left.
            if (File.Exists(trial) && !Directory.Exists(next))
            {
                TryRemove(ready);
                return;
            }
            string version = Read(ready);
            if (version == null || !Plain(next))
            {
                if (!File.Exists(trial)) TryRemove(ready);
                return;
            }
            // The new version may need a newer Microsoft runtime than this one.
            string checker = Path.Combine(next, "PseudoCraft-Prerequisites.exe");
            int code = host.Probe(checker);
            if (code == 3)
            {
                host.Explain(checker);
                return;
            }
            if (code != 0)
            {
                Write(refused, version);
                TryRemove(ready);
                return;
            }
            if (!Closed()) return;
            // Without a trial, a previous version left here is garbage.
            if (!File.Exists(trial) && !TryRemoveTree(previous)) return;
            if (!TryRemove(confirmed) || !TryRemove(launched)) return;
            Write(trial, version);
            if (!TryMove(application, previous))
            {
                TryRemove(trial);
                return;
            }
            if (!TryMove(next, application))
            {
                if (TryMove(previous, application)) TryRemove(trial);
                return;
            }
            TryRemove(ready);
        }

        // `essai` is there: open the tried version, or go back.
        private bool Try()
        {
            // Not swapped yet.
            if (File.Exists(ready) && Directory.Exists(next)) return Open() != null;
            string version = Read(trial);
            if (Confirmed(version)) return Open() != null;
            if (!Plain(previous))
            {
                // Nothing to go back to: what an interrupted return left.
                TryRemove(trial);
                TryRemove(launched);
                TryRemove(confirmed);
                TryRemoveTree(next);
                return Open() != null;
            }
            if (File.Exists(launched))
            {
                // It was opened and never confirmed. Still open, it may yet.
                if (InUse(executable)) return Open() != null;
                return GoBack(version);
            }
            Write(launched, version ?? "");
            IRunningApplication running = Open();
            if (running == null) return GoBack(version);
            long start = host.Milliseconds;
            while (true)
            {
                // Read before the files: it may confirm just before it exits.
                bool exited = running.HasExited;
                if (Confirmed(version) || !File.Exists(trial)) return true;
                if (exited) break;
                if (host.Milliseconds - start >= TrialWait) return true;
                host.Wait(200);
            }
            started = false;
            return GoBack(version);
        }

        private bool GoBack(string version)
        {
            // First, so that an interruption cannot apply it again.
            if (version != null) Write(refused, version);
            TryRemove(ready);
            TryRemoveTree(next);
            if (Closed() && TryMove(application, next))
            {
                if (TryMove(previous, application))
                {
                    TryRemove(trial);
                    TryRemove(launched);
                    TryRemove(confirmed);
                    TryRemoveTree(next);
                    notice = Notice.RolledBack;
                    return Open() != null;
                }
                TryMove(next, application);
            }
            // Left as it is, for the next start.
            notice = Notice.NotRestored;
            return Open() != null;
        }

        private IRunningApplication Open()
        {
            if (!File.Exists(executable)) return null;
            // The folder of the launcher, so that nothing pins `_application`.
            IRunningApplication running = host.Start(executable, root);
            started = running != null;
            return running;
        }

        private bool Confirmed(string version)
        {
            return version != null && Read(confirmed) == version;
        }

        private static string Read(string path)
        {
            try
            {
                if (!File.Exists(path)) return null;
                using (var reader = new StreamReader(path))
                {
                    var text = new char[64];
                    return new string(text, 0, reader.ReadBlock(text, 0, text.Length)).Trim();
                }
            }
            catch (IOException) { return null; }
            catch (UnauthorizedAccessException) { return null; }
        }

        // Windows lets a folder be renamed under the programs running from it,
        // so a rename proves nothing. Waits a moment for one which is closing.
        private bool Closed()
        {
            long start = host.Milliseconds;
            while (InUse(executable))
            {
                if (host.Milliseconds - start >= RenameWait) return false;
                host.Wait(250);
            }
            return true;
        }

        // A running executable refuses to be opened for writing.
        private static bool InUse(string path)
        {
            if (!File.Exists(path)) return false;
            try
            {
                using (File.Open(path, FileMode.Open, FileAccess.ReadWrite, FileShare.None)) { }
                return false;
            }
            catch (IOException) { return true; }
            catch (UnauthorizedAccessException) { return true; }
        }

        private void Done(string operation, string path)
        {
            if (done != null) done(operation + " " + path.Substring(root.Length).TrimStart('\\'));
        }

        private void Write(string path, string text)
        {
            using (var stream = new FileStream(path, FileMode.Create, FileAccess.Write, FileShare.None))
            {
                byte[] bytes = Encoding.ASCII.GetBytes(text);
                stream.Write(bytes, 0, bytes.Length);
                stream.Flush(true);
            }
            Done("write", path);
        }

        // Retried: a process which is closing may still hold a file.
        private bool TryMove(string from, string to)
        {
            long start = host.Milliseconds;
            while (true)
            {
                try
                {
                    Directory.Move(from, to);
                    break;
                }
                catch (IOException) { }
                catch (UnauthorizedAccessException) { }
                if (!Directory.Exists(from) || Directory.Exists(to) ||
                    host.Milliseconds - start >= RenameWait) return false;
                host.Wait(250);
            }
            Done("rename " + from.Substring(root.Length).TrimStart('\\') + " ->", to);
            return true;
        }

        private bool TryRemove(string path)
        {
            try
            {
                if (File.Exists(path))
                {
                    File.SetAttributes(path, FileAttributes.Normal);
                    File.Delete(path);
                    Done("delete", path);
                }
                return true;
            }
            catch (IOException) { return false; }
            catch (UnauthorizedAccessException) { return false; }
        }

        // A link is removed itself: what it points to is never entered.
        private bool TryRemoveTree(string path)
        {
            try
            {
                if (!Directory.Exists(path)) return TryRemove(path);
                bool emptied = true;
                if (!IsLink(path))
                    foreach (string entry in Directory.GetFileSystemEntries(path))
                        emptied &= TryRemoveTree(entry);
                if (!emptied) return false;
                Directory.Delete(path, false);
                Done("delete", path);
                return true;
            }
            catch (IOException) { return false; }
            catch (UnauthorizedAccessException) { return false; }
        }

        private static bool Plain(string folder)
        {
            return Directory.Exists(folder) && !IsLink(folder);
        }

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        private struct FindData
        {
            internal uint Attributes;
            internal System.Runtime.InteropServices.ComTypes.FILETIME Created, Accessed, Written;
            internal uint SizeHigh, SizeLow, ReparseTag, Reserved;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] internal string Name;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 14)] internal string ShortName;
        }

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern IntPtr FindFirstFileW(string path, out FindData data);
        [DllImport("kernel32.dll")]
        private static extern bool FindClose(IntPtr handle);

        // A junction, mount point or symbolic link. The folders of OneDrive are
        // reparse points too, but they do not stand for another name.
        private static bool IsLink(string path)
        {
            if ((File.GetAttributes(path) & FileAttributes.ReparsePoint) == 0) return false;
            FindData data;
            IntPtr handle = FindFirstFileW(path, out data);
            if (handle == new IntPtr(-1)) return true;
            FindClose(handle);
            return (data.ReparseTag & 0x20000000) != 0;
        }
    }

    internal sealed class ProcessHost : ILauncherHost
    {
        private sealed class Running : IRunningApplication
        {
            private readonly Process process;
            internal Running(Process process) { this.process = process; }
            public bool HasExited { get { return process.HasExited; } }
        }

        private readonly Stopwatch clock = Stopwatch.StartNew();
        private readonly Action<Notice> tell;

        internal ProcessHost(Action<Notice> tell) { this.tell = tell; }

        private static Process Launch(string executable, string folder, string argument)
        {
            try
            {
                return Process.Start(new ProcessStartInfo
                {
                    FileName = executable, Arguments = argument, WorkingDirectory = folder,
                    UseShellExecute = false
                });
            }
            catch (Win32Exception) { return null; }
            catch (IOException) { return null; }
            catch (InvalidOperationException) { return null; }
        }

        public IRunningApplication Start(string executable, string folder)
        {
            Process process = Launch(executable, folder, "--depuis-lanceur");
            return process == null ? null : new Running(process);
        }

        public int Probe(string checker)
        {
            using (Process process = Launch(checker, Path.GetDirectoryName(checker), "--probe"))
            {
                if (process == null) return -1;
                if (process.WaitForExit(30000)) return process.ExitCode;
                try { process.Kill(); process.WaitForExit(5000); }
                catch (Win32Exception) { }
                catch (InvalidOperationException) { }
                return -1;
            }
        }

        public void Explain(string checker)
        {
            using (Launch(checker, Path.GetDirectoryName(checker), "--check")) { }
        }

        public void Wait(int milliseconds) { Thread.Sleep(milliseconds); }

        public long Milliseconds { get { return clock.ElapsedMilliseconds; } }

        public void Tell(Notice notice) { tell(notice); }
    }
}
