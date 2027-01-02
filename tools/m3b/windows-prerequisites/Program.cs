using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows.Forms;
using Microsoft.Win32;

namespace PseudoCraft.Prerequisites
{
    internal enum Status { Ready, Missing, Incompatible }

    internal sealed class Result
    {
        internal readonly Status Crt;
        internal readonly Status WebView;
        internal Result(Status crt, Status webView) { Crt = crt; WebView = webView; }
        internal bool Ready { get { return Crt == Status.Ready && WebView == Status.Ready; } }
    }

    internal static class Check
    {
        internal static readonly string[] CrtDlls = {
            "msvcp140.dll", "msvcp140_1.dll", "vcruntime140.dll", "vcruntime140_1.dll"
        };

        // MSVC forms are compatible with a runtime at least as recent as the tested build floor.
        internal static Status CrtStatus(IEnumerable<Version> files, Version floor)
        {
            bool missing = false, incompatible = false;
            foreach (Version file in files)
            {
                if (file == null) missing = true;
                else if (file.Major != floor.Major || file < floor) incompatible = true;
            }
            return incompatible ? Status.Incompatible : missing ? Status.Missing : Status.Ready;
        }

        // SDK versions begin 1.0.*; the comparable runtime floor is the third component.
        internal static Status WebStatus(IEnumerable<string> versions, int buildFloor, Func<Version, bool> binaryIsX64)
        {
            bool incompatible = false;
            foreach (string value in versions)
            {
                if (String.IsNullOrEmpty(value) || value == "0.0.0.0") continue;
                Version version;
                if (Version.TryParse(value, out version) && version.Revision >= 0 &&
                    value == version.ToString(4) && version.Build >= buildFloor && binaryIsX64(version))
                    return Status.Ready;
                incompatible = true;
            }
            return incompatible ? Status.Incompatible : Status.Missing;
        }

        internal static Version X64FileVersion(string path)
        {
            // Fixed, system-derived paths only. Parse the PE header without loading
            // any DLL; no imported DLL can run initialization code during the check.
            if (!File.Exists(path)) return null;
            using (var stream = File.Open(path, FileMode.Open, FileAccess.Read, FileShare.Read | FileShare.Delete))
            using (var reader = new BinaryReader(stream))
            {
                if (stream.Length < 64 || reader.ReadUInt16() != 0x5a4d)
                    return new Version(0, 0);
                stream.Position = 0x3c;
                uint pe = reader.ReadUInt32();
                if (pe < 64 || pe > stream.Length - 6) return new Version(0, 0);
                stream.Position = pe;
                if (reader.ReadUInt32() != 0x00004550 || reader.ReadUInt16() != 0x8664)
                    return new Version(0, 0);
            }
            var info = FileVersionInfo.GetVersionInfo(path);
            return new Version(info.FileMajorPart, info.FileMinorPart, info.FileBuildPart, info.FilePrivatePart);
        }

        private const string WebKey =
            @"SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";

        private static string WebPv(RegistryHive hive, RegistryView view)
        {
            using (var root = RegistryKey.OpenBaseKey(hive, view))
            using (var key = root.OpenSubKey(WebKey, false))
                return key == null ? null : key.GetValue("pv", null, RegistryValueOptions.DoNotExpandEnvironmentNames) as string;
        }

        private static bool RuntimeAt(string knownRoot, Version expected)
        {
            if (String.IsNullOrEmpty(knownRoot)) return false;
            string executable = Path.Combine(knownRoot,
                @"Microsoft\EdgeWebView\Application", expected.ToString(4), "msedgewebview2.exe");
            Version actual = X64FileVersion(executable);
            return actual != null && actual == expected;
        }

        // A quarantined/faulty system DLL can still have a valid PE/version.
        // Confirm that the loader accepts the fixed System32 copy, without
        // ever consulting the user PATH or loading a file from the app folder.
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern IntPtr LoadLibraryEx(string name, IntPtr reserved, uint flags);
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern uint GetModuleFileName(IntPtr module, StringBuilder name, int capacity);
        [DllImport("kernel32.dll")]
        private static extern bool FreeLibrary(IntPtr module);

        private static bool CanLoadSystemCopy(string path)
        {
            const uint loadLibrarySearchSystem32 = 0x00000800;
            IntPtr module = LoadLibraryEx(path, IntPtr.Zero, loadLibrarySearchSystem32);
            if (module == IntPtr.Zero) return false;
            try
            {
                var image = new StringBuilder(2048);
                uint length = GetModuleFileName(module, image, image.Capacity);
                return length > 0 && length < image.Capacity &&
                    String.Equals(image.ToString(), path, StringComparison.OrdinalIgnoreCase);
            }
            finally { FreeLibrary(module); }
        }

        internal static Result OnWindows()
        {
            string system = Environment.SystemDirectory;
            var versions = new List<Version>();
            foreach (string dll in CrtDlls) versions.Add(X64FileVersion(Path.Combine(system, dll)));
            Status crt = CrtStatus(versions, Version.Parse(BuildPins.MinimumCrt));
            if (crt == Status.Ready)
                foreach (string dll in CrtDlls)
                    if (!CanLoadSystemCopy(Path.Combine(system, dll))) { crt = Status.Incompatible; break; }

            int floor = Version.Parse(BuildPins.MinimumWebView2).Build;
            string machine = WebPv(RegistryHive.LocalMachine, RegistryView.Registry32);
            string user = WebPv(RegistryHive.CurrentUser, RegistryView.Registry64);
            // Pair registration and executable within the same installation scope.
            // Never execute or follow a raw path supplied by a registry value.
            Status systemWeb = WebStatus(new[] { machine }, floor, version =>
                RuntimeAt(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFilesX86), version)
                || RuntimeAt(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles), version));
            Status userWeb = WebStatus(new[] { user }, floor, version =>
                RuntimeAt(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), version));
            Status web = systemWeb == Status.Ready || userWeb == Status.Ready ? Status.Ready
                : systemWeb == Status.Incompatible || userWeb == Status.Incompatible ? Status.Incompatible
                : Status.Missing;
            return new Result(crt, web);
        }
    }

    internal static class Messages
    {
        internal const string CrtDocs =
            "https://aka.ms/vs/17/release/vc_redist.x64.exe";
        internal const string WebDocs =
            "https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution#offline-deployment";

        private static string State(Status value, bool fr)
        {
            if (value == Status.Missing) return fr ? "manquant" : "missing";
            return fr ? "incompatible ou trop ancien" : "incompatible or too old";
        }

        internal static string Describe(Result r, bool fr)
        {
            var lines = new List<string>();
            lines.Add(fr ? "PseudoCraft ne peut pas démarrer sur ce poste." : "PseudoCraft cannot start on this computer.");
            if (r.Crt != Status.Ready)
                lines.Add("• Microsoft Visual C++ Redistributable (x64) : " + State(r.Crt, fr)
                    + (fr ? " — prenez la version 64 bits (x64), pas x86" : " — take the 64-bit (x64) version, not x86"));
            if (r.WebView != Status.Ready)
                lines.Add("• Microsoft Edge WebView2 Evergreen Runtime (x64) : " + State(r.WebView, fr));
            lines.Add(fr ? "Installez les prérequis officiels, ou demandez à votre service informatique de préparer ce poste, puis réessayez. PseudoCraft ne télécharge et n’installe aucun de ces prérequis."
                         : "Install the official prerequisites, or ask your IT team to prepare this computer, then try again. PseudoCraft does not download or install these prerequisites.");
            return String.Join(Environment.NewLine, lines.ToArray());
        }
    }

    internal static class Program
    {
        [DllImport("kernel32.dll", SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        private static extern bool IsWow64Process2(IntPtr process, out ushort machine, out ushort nativeMachine);

        private static bool NativeX64()
        {
            using (Process self = Process.GetCurrentProcess())
            {
                ushort processMachine, nativeMachine;
                if (!IsWow64Process2(self.Handle, out processMachine, out nativeMachine))
                    throw new Win32Exception(Marshal.GetLastWin32Error());
                return nativeMachine == 0x8664 && processMachine == 0;
            }
        }

        [STAThread]
        internal static int Main(string[] args)
        {
            bool probe = args.Length == 1 && args[0] == "--probe";
            bool check = args.Length == 1 && args[0] == "--check";
            if (args.Length != 0 && !probe && !check) return 64;
            try
            {
                if (!NativeX64())
                {
                    if (!probe) Alert("Cette version requiert Windows x64 natif.",
                        "This release requires native x64 Windows.");
                    return 2;
                }
                Result result = Check.OnWindows();
                if (!result.Ready)
                {
                    if (!probe) ShowPrerequisites(result);
                    return 3;
                }
                if (probe || check) return 0;
                return StartApplication(probe);
            }
            catch (Exception ex)
            {
                if (!ExpectedFailure(ex)) throw;
                if (!probe) Alert("Impossible de vérifier les prérequis. Consultez le guide Windows fourni avec le paquet.",
                    "Could not check the prerequisites. See the Windows guide included in the package.");
                return 5;
            }
        }

        private static bool ExpectedFailure(Exception ex)
        {
            return ex is IOException || ex is UnauthorizedAccessException || ex is Win32Exception ||
                ex is System.Security.SecurityException || ex is InvalidOperationException ||
                ex is EntryPointNotFoundException;
        }

        private static int StartApplication(bool probe)
        {
            try
            {
                string root = AppDomain.CurrentDomain.BaseDirectory;
                string executable = Path.Combine(root, "pseudocraft.exe");
                // The portable layout can be updated; `_mise-a-jour` alone is
                // an interrupted update.
                if (File.Exists(Path.Combine(root, "_application", "PseudoCraft-TXT-EXPERIMENTAL.exe")) ||
                    (Directory.Exists(Path.Combine(root, "_mise-a-jour")) && !File.Exists(executable)))
                {
                    if (!new Swap(root, new ProcessHost(Tell)).Run()) throw new InvalidOperationException();
                    return 0;
                }
                using (Process child = Process.Start(new ProcessStartInfo
                {
                    FileName = executable, WorkingDirectory = root, UseShellExecute = false
                }))
                {
                    if (child == null) throw new InvalidOperationException();
                }
                return 0;
            }
            catch (Exception ex)
            {
                if (!ExpectedFailure(ex)) throw;
                if (!probe) Alert("Impossible de démarrer PseudoCraft. Décompressez l’intégralité du ZIP ou réinstallez l’application.",
                    "Could not launch PseudoCraft. Extract the entire ZIP or reinstall the application.");
                return 4;
            }
        }

        private static void Tell(Notice notice)
        {
            if (notice == Notice.RolledBack)
                Alert("La nouvelle version n’a pas démarré : PseudoCraft est revenu à la version précédente.",
                    "The new version did not start: PseudoCraft went back to the previous one.");
            else
                Alert("La mise à jour n’a pas démarré et n’a pas pu être annulée. Fermez PseudoCraft puis relancez-le.",
                    "The update did not start and could not be undone. Close PseudoCraft, then open it again.");
        }

        private static void Alert(string fr, string en)
        {
            MessageBox.Show(fr + Environment.NewLine + Environment.NewLine + en,
                "PseudoCraft", MessageBoxButtons.OK, MessageBoxIcon.Warning);
        }

        private static void ShowPrerequisites(Result result)
        {
            Application.EnableVisualStyles();
            using (var form = new Form())
            using (var panel = new FlowLayoutPanel())
            {
                form.Text = "PseudoCraft – Prérequis / prerequisites";
                form.StartPosition = FormStartPosition.CenterScreen;
                form.ClientSize = new Size(625, 370);
                form.MinimumSize = new Size(540, 360);
                panel.Dock = DockStyle.Fill;
                panel.FlowDirection = FlowDirection.TopDown;
                panel.WrapContents = false;
                panel.AutoScroll = true;
                panel.Padding = new Padding(12);
                foreach (bool fr in new[] { true, false })
                {
                    var explanation = new Label
                    {
                        AutoSize = true, MaximumSize = new Size(560, 0),
                        Text = Messages.Describe(result, fr),
                        Margin = new Padding(3, 5, 3, 15)
                    };
                    panel.Controls.Add(explanation);
                }
                if (result.Crt != Status.Ready) AddDocs(panel, "Microsoft : Visual C++ x64 (pas x86 / not x86) — téléchargement / download", Messages.CrtDocs);
                if (result.WebView != Status.Ready) AddDocs(panel, "Microsoft : WebView2 Evergreen x64 — documentation / instructions", Messages.WebDocs);
                var close = new Button { AutoSize = true, Text = "Fermer / Close", DialogResult = DialogResult.OK };
                panel.Controls.Add(close);
                form.CancelButton = close;
                form.Controls.Add(panel);
                form.ShowDialog();
            }
        }

        private static void AddDocs(Control panel, string title, string url)
        {
            var link = new LinkLabel { AutoSize = true, Text = title };
            link.LinkClicked += delegate
            {
                try { using (Process browser = Process.Start(new ProcessStartInfo(url) { UseShellExecute = true })) { } }
                catch (Exception ex)
                {
                    if (!ExpectedFailure(ex)) throw;
                    Alert("Impossible d’ouvrir le navigateur : " + url, "Could not open the browser: " + url);
                }
            };
            panel.Controls.Add(link);
        }
    }
}
