using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Threading;

namespace PseudoCraft.Prerequisites
{
    // The swap of versions, on real temporary folders. The application, the
    // prerequisite check and the clock are simulated. Version "1" is installed
    // and version "2" staged.
    internal static partial class Tests
    {
        // What the application of version "2" does when it is opened.
        private enum App { Confirms, Crashes, StaysUnconfirmed, ConfirmsAndCleans, CannotStart }

        private sealed class FakeHost : ILauncherHost
        {
            private sealed class Running : IRunningApplication
            {
                internal bool Exited;
                public bool HasExited { get { return Exited; } }
            }

            private readonly World world;
            internal App Behaviour = App.Confirms;
            internal int ProbeCode;
            internal Action OnStart;
            internal readonly List<string> Started = new List<string>();
            internal readonly List<Notice> Notices = new List<Notice>();
            internal int Explained, Probed;
            private long now;

            internal FakeHost(World world) { this.world = world; }

            public IRunningApplication Start(string executable, string folder)
            {
                Require(folder == world.Root, "the application starts in the folder of the launcher");
                string version = File.ReadAllText(executable);
                if (version == "2" && Behaviour == App.CannotStart) return null;
                Started.Add(version);
                if (OnStart != null) OnStart();
                bool tried = File.Exists(world.Work("essai")) && File.ReadAllText(world.Work("essai")) == version;
                if (version == "2" && tried &&
                    (Behaviour == App.Confirms || Behaviour == App.ConfirmsAndCleans))
                {
                    File.WriteAllText(world.Work("confirme"), version);
                    if (Behaviour == App.ConfirmsAndCleans)
                    {
                        Directory.Delete(world.Work("ancien"), true);
                        foreach (string name in new[] { "lance", "essai", "confirme" })
                            File.Delete(world.Work(name));
                    }
                }
                return new Running { Exited = version == "2" && Behaviour == App.Crashes };
            }

            public int Probe(string checker)
            {
                Probed++;
                Require(checker == Path.Combine(world.Work("nouveau"), "PseudoCraft-Prerequisites.exe"),
                    "the staged checker is the one asked");
                return ProbeCode;
            }

            public void Explain(string checker) { Explained++; }
            public void Wait(int milliseconds) { now += milliseconds; }
            public long Milliseconds { get { return now; } }
            public void Tell(Notice notice) { Notices.Add(notice); }
        }

        private sealed class World : IDisposable
        {
            internal readonly string Root =
                Path.Combine(Path.GetTempPath(), "pseudocraft-swap-" + Guid.NewGuid().ToString("N"));
            internal readonly List<string> Operations = new List<string>();

            internal World(bool staged = true)
            {
                Install(Application, "1");
                if (!staged) return;
                Install(Work("nouveau"), "2");
                File.WriteAllText(Work("pret"), "2");
            }

            internal string Application { get { return Path.Combine(Root, "_application"); } }
            internal string Work(string name) { return Path.Combine(Root, "_mise-a-jour", name); }

            internal static void Install(string folder, string version)
            {
                Directory.CreateDirectory(Path.Combine(folder, "lib"));
                foreach (string name in Files) File.WriteAllText(Path.Combine(folder, name), version);
            }

            private static readonly string[] Files = {
                "PseudoCraft-TXT-EXPERIMENTAL.exe", "PseudoCraft-Prerequisites.exe", @"lib\a.dll"
            };

            // The one version `_application` holds completely.
            internal string Version
            {
                get
                {
                    var found = Files.Select(name => Path.Combine(Application, name))
                        .Select(path => File.Exists(path) ? File.ReadAllText(path) : "missing")
                        .Distinct().ToArray();
                    return found.Length == 1 ? found[0] : "broken";
                }
            }

            internal string State
            {
                get
                {
                    if (!Directory.Exists(Root)) return "";
                    return String.Join("|", Directory.GetFileSystemEntries(Root, "*", SearchOption.AllDirectories)
                        .Select(path => path.Substring(Root.Length) +
                            (File.Exists(path) ? "=" + File.ReadAllText(path) : ""))
                        .OrderBy(entry => entry).ToArray());
                }
            }

            internal bool Has(string name)
            {
                return File.Exists(Work(name)) || Directory.Exists(Work(name));
            }

            // One start of the launcher. `stop` fails after that many changes.
            internal bool Start(FakeHost host, int stop = 0, Func<Exception> failure = null,
                int otherLauncherWait = 100)
            {
                Operations.Clear();
                return new Swap(Root, host, operation =>
                {
                    Operations.Add(operation);
                    if (Operations.Count == stop)
                        throw failure == null ? new Interruption() : failure();
                }, otherLauncherWait).Run();
            }

            public void Dispose()
            {
                if (Directory.Exists(Root)) Directory.Delete(Root, true);
            }
        }

        private static void Require(bool condition, string name)
        {
            if (!condition) throw new Exception("Test failed: " + name);
        }

        private static void Junction(string link, string target)
        {
            using (Process process = Process.Start(new ProcessStartInfo("cmd.exe",
                "/c mklink /J \"" + link + "\" \"" + target + "\"")
                { UseShellExecute = false, RedirectStandardOutput = true }))
            {
                process.WaitForExit();
                Require(process.ExitCode == 0, "junction created");
            }
        }

        // A file a running process holds: its folders cannot be renamed.
        private static FileStream Hold(string path)
        {
            return new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read);
        }

        private static void SwapTests()
        {
            StartsAndReturns();
            Refusals();
            Locks();
            Interruptions();
        }

        private static void StartsAndReturns()
        {
            using (var world = new World(false))
            {
                var host = new FakeHost(world);
                Expect(world.Start(host) && world.Operations.Count == 0 && host.Started.SequenceEqual(new[] { "1" }),
                    "without an update the application is only opened");
            }
            using (var world = new World())
            {
                var host = new FakeHost(world);
                Expect(world.Start(host) && world.Version == "2" && host.Started.SequenceEqual(new[] { "2" }) &&
                    world.Has("confirme") && world.Has("essai") && world.Has("ancien") && !world.Has("pret") &&
                    !world.Has("nouveau") && host.Notices.Count == 0,
                    "a staged version is swapped in, tried and confirmed");
                Expect(world.Operations.SequenceEqual(new[] {
                    @"write _mise-a-jour\essai",
                    @"rename _application -> _mise-a-jour\ancien",
                    @"rename _mise-a-jour\nouveau -> _application",
                    @"delete _mise-a-jour\pret",
                    @"write _mise-a-jour\lance" }), "the swap is made in this order");
                string state = world.State;
                var later = new FakeHost(world);
                Expect(world.Start(later) && world.State == state && later.Started.SequenceEqual(new[] { "2" }),
                    "a confirmed version is never taken back");
            }
            using (var world = new World())
            {
                var host = new FakeHost(world) { Behaviour = App.ConfirmsAndCleans };
                Expect(world.Start(host) && world.Version == "2" && host.Notices.Count == 0 &&
                    host.Milliseconds == 0, "a trial already cleaned up counts as confirmed");
            }
            foreach (App behaviour in new[] { App.Crashes, App.CannotStart })
                using (var world = new World())
                {
                    var host = new FakeHost(world) { Behaviour = behaviour };
                    Expect(world.Start(host) && world.Version == "1" && host.Started.Last() == "1" &&
                        File.ReadAllText(world.Work("refuse")) == "2" &&
                        !world.Has("essai") && !world.Has("lance") && !world.Has("nouveau") &&
                        !world.Has("ancien") && !world.Has("pret") &&
                        host.Notices.SequenceEqual(new[] { Notice.RolledBack }),
                        "back to the previous version when the new one " + behaviour);
                }
            using (var world = new World())
            {
                var host = new FakeHost(world) { Behaviour = App.StaysUnconfirmed };
                Expect(world.Start(host) && world.Version == "2" && host.Milliseconds == 60000 &&
                    world.Has("essai") && world.Has("lance") && world.Has("ancien") && host.Notices.Count == 0,
                    "a version still running after 60 s is left alone");
                string state = world.State;
                using (Hold(Path.Combine(world.Application, "PseudoCraft-TXT-EXPERIMENTAL.exe")))
                {
                    var second = new FakeHost(world) { Behaviour = App.StaysUnconfirmed };
                    Expect(world.Start(second) && world.State == state && second.Started.SequenceEqual(new[] { "2" }),
                        "and left alone while it still runs");
                }
                var third = new FakeHost(world);
                Expect(world.Start(third) && world.Version == "1" && third.Started.SequenceEqual(new[] { "1" }),
                    "once closed without confirmation, the previous version comes back");
            }
            using (var world = new World())
            {
                var host = new FakeHost(world) { Behaviour = App.Crashes };
                FileStream child = null;
                host.OnStart = () =>
                {
                    if (child == null && world.Version == "2")
                        child = Hold(Path.Combine(world.Application, @"lib\a.dll"));
                };
                Expect(world.Start(host) && world.Version == "2" && world.Has("essai") && world.Has("ancien") &&
                    File.ReadAllText(world.Work("refuse")) == "2" && host.Milliseconds >= 10000 &&
                    host.Notices.SequenceEqual(new[] { Notice.NotRestored }),
                    "a return which cannot be made is retried 10 s, reported and kept");
                child.Dispose();
                var later = new FakeHost(world);
                Expect(world.Start(later) && world.Version == "1" &&
                    later.Notices.SequenceEqual(new[] { Notice.RolledBack }), "and made at the next start");
            }
        }

        private static void Refusals()
        {
            foreach (int code in new[] { 1, 2, 5, 64, -1 })
                using (var world = new World())
                {
                    var host = new FakeHost(world) { ProbeCode = code };
                    Expect(world.Start(host) && world.Version == "1" && File.ReadAllText(world.Work("refuse")) == "2" &&
                        !world.Has("pret") && !world.Has("essai") && host.Explained == 0,
                        "a staged version whose check answers " + code + " is refused");
                }
            using (var world = new World())
            {
                var host = new FakeHost(world) { ProbeCode = 3 };
                Expect(world.Start(host) && world.Version == "1" && host.Explained == 1 && world.Has("pret") &&
                    !world.Has("refuse") && world.Operations.Count == 0,
                    "missing prerequisites are explained and the version kept ready");
            }
            using (var world = new World())
            {
                var host = new FakeHost(world);
                using (Hold(Path.Combine(world.Application, @"lib\a.dll")))
                    Expect(world.Start(host) && world.Version == "1" && world.Has("pret") && !world.Has("essai") &&
                        host.Milliseconds >= 10000 && host.Started.SequenceEqual(new[] { "1" }),
                        "while the application closes slowly, nothing is swapped");
                Expect(world.Start(new FakeHost(world)) && world.Version == "2", "it is swapped at the next start");
            }
            using (var world = new World())
            {
                // A real program running from `_application`, started elsewhere:
                // Windows would let the folder be renamed under it.
                string executable = Path.Combine(world.Application, "PseudoCraft-TXT-EXPERIMENTAL.exe");
                File.Copy(Path.Combine(Environment.SystemDirectory, "PING.EXE"), executable, true);
                using (Process running = Process.Start(new ProcessStartInfo(executable, "-n 60 127.0.0.1")
                    { UseShellExecute = false, CreateNoWindow = true, WorkingDirectory = world.Root }))
                {
                    try
                    {
                        var host = new FakeHost(world);
                        bool opened = new Swap(world.Root, host).Run();
                        Expect(opened && world.Has("pret") && world.Has("nouveau") && !world.Has("ancien") &&
                            !world.Has("essai") && host.Milliseconds >= 10000,
                            "nothing is swapped under a running application");
                    }
                    finally
                    {
                        running.Kill();
                        running.WaitForExit();
                    }
                }
            }
            using (var world = new World())
            {
                var host = new FakeHost(world);
                using (Hold(Path.Combine(world.Work("nouveau"), @"lib\a.dll")))
                    Expect(world.Start(host) && world.Version == "1" && world.Has("pret") && !world.Has("essai") &&
                        !world.Has("ancien"), "a staged folder which cannot move leaves the current version");
                Expect(world.Start(new FakeHost(world)) && world.Version == "2", "and is tried again");
            }
            using (var world = new World())
            {
                World.Install(world.Work("ancien"), "0");
                File.WriteAllText(world.Work("confirme"), "2");
                File.WriteAllText(world.Work("lance"), "2");
                var host = new FakeHost(world);
                Expect(world.Start(host) && world.Version == "2" &&
                    File.ReadAllText(Path.Combine(world.Work("ancien"), @"lib\a.dll")) == "1",
                    "leftovers of an earlier update are replaced");
            }
            using (var world = new World(false))
            {
                Directory.CreateDirectory(world.Work(""));
                Directory.Move(world.Application, world.Work("ancien"));
                Expect(world.Start(new FakeHost(world)) && world.Version == "1",
                    "a missing application is put back");
            }
        }

        private static void Locks()
        {
            foreach (bool abandoned in new[] { false, true })
                using (var world = new World())
                using (var release = new ManualResetEvent(false))
                using (var taken = new ManualResetEvent(false))
                using (var mutex = new Mutex(false, Swap.MutexName(world.Root + "\\")))
                {
                    var other = new Thread(() =>
                    {
                        mutex.WaitOne();
                        taken.Set();
                        release.WaitOne();
                        if (!abandoned) mutex.ReleaseMutex();
                    });
                    other.Start();
                    taken.WaitOne();
                    var host = new FakeHost(world);
                    if (abandoned)
                    {
                        release.Set();
                        other.Join();
                        Expect(world.Start(host) && world.Version == "2", "an abandoned lock is taken over");
                    }
                    else
                    {
                        string state = world.State;
                        Expect(world.Start(host) && world.State == state && host.Started.SequenceEqual(new[] { "1" }),
                            "a second launcher only opens the application");
                        release.Set();
                        other.Join();
                    }
                }

            foreach (string linked in new[] { "_mise-a-jour", @"_mise-a-jour\nouveau", "_application" })
                using (var world = new World())
                using (var outside = new World())
                {
                    string link = Path.Combine(world.Root, linked);
                    string target = Path.Combine(outside.Root, "target");
                    Directory.Move(link, target);
                    Junction(link, target);
                    string state = outside.State;
                    var host = new FakeHost(world);
                    // A staged folder which is a link only loses its readiness.
                    Expect(world.Start(host) && outside.State == state && host.Probed == 0 &&
                        host.Started.SequenceEqual(new[] { "1" }) &&
                        world.Operations.All(operation => operation == @"delete _mise-a-jour\pret"),
                        "no swap through a link at " + linked);
                    Directory.Delete(link);
                }
            using (var world = new World())
            using (var outside = new World())
            {
                World.Install(world.Work("ancien"), "0");
                string link = Path.Combine(world.Work("ancien"), "link");
                Junction(link, outside.Root);
                string state = outside.State;
                Expect(world.Start(new FakeHost(world)) && world.Version == "2" && outside.State == state,
                    "removing a folder never follows a link inside it");
            }
        }

        private sealed class Scenario
        {
            internal string Name;
            internal App Behaviour;
            internal int ProbeCode;
            internal bool Leftover;
            // The version the next start must end with, from the change the stop followed.
            internal Func<string, string> Expected;

            internal World Build()
            {
                var world = new World();
                if (Leftover) World.Install(world.Work("ancien"), "0");
                return world;
            }

            internal FakeHost Host(World world)
            {
                return new FakeHost(world) { Behaviour = Behaviour, ProbeCode = ProbeCode };
            }
        }

        // One more start changes nothing and opens the application once: no loop.
        private static void Settled(World world, Scenario scenario, string version, string name)
        {
            string state = world.State;
            FakeHost host = scenario.Host(world);
            Require(world.Start(host) && world.State == state && host.Started.SequenceEqual(new[] { version }),
                "settled after " + name);
        }

        private static void Interruptions()
        {
            var scenarios = new[]
            {
                // A stop after `lance` looks like a version which did not start.
                new Scenario { Name = "confirmed", Behaviour = App.Confirms,
                    Expected = stop => stop == @"write _mise-a-jour\lance" ? "1" : "2" },
                new Scenario { Name = "leftover", Behaviour = App.Confirms, Leftover = true,
                    Expected = stop => stop == @"write _mise-a-jour\lance" ? "1" : "2" },
                new Scenario { Name = "crash", Behaviour = App.Crashes, Expected = stop => "1" },
                new Scenario { Name = "refused", Behaviour = App.Confirms, ProbeCode = 1, Expected = stop => "1" },
            };
            foreach (Scenario scenario in scenarios)
            {
                int count;
                using (var world = scenario.Build())
                {
                    world.Start(scenario.Host(world));
                    count = world.Operations.Count;
                }
                int twice = 0;
                for (int stop = 1; stop <= count; stop++)
                {
                    string after, expected;
                    int recovery;
                    using (var world = scenario.Build())
                    {
                        bool stopped = false;
                        try { world.Start(scenario.Host(world), stop); }
                        catch (Interruption) { stopped = true; }
                        after = world.Operations[stop - 1];
                        expected = scenario.Expected(after);
                        Require(stopped, "stopped after " + after);
                        FakeHost next = scenario.Host(world);
                        Require(world.Start(next) && world.Version == expected && next.Started.Last() == expected,
                            scenario.Name + ": next start after " + after + " gives " + world.Version);
                        recovery = world.Operations.Count;
                        Settled(world, scenario, expected, after);
                        Console.WriteLine("OK: " + scenario.Name + ": stop after '" + after +
                            "', the next start runs " + expected);
                    }
                    // The recovery itself may be interrupted.
                    for (int again = 1; again <= recovery; again++, twice++)
                        using (var world = scenario.Build())
                        {
                            try { world.Start(scenario.Host(world), stop); }
                            catch (Interruption) { }
                            try { world.Start(scenario.Host(world), again); }
                            catch (Interruption) { }
                            FakeHost last = scenario.Host(world);
                            bool opened = world.Start(last);
                            string version = world.Version;
                            // A second cut after `lance` also brings the previous version back.
                            Require(opened && (version == expected || version == "1") && last.Started.Last() == version,
                                scenario.Name + ": two stops, " + stop + " and " + again + ", give " + version);
                            Settled(world, scenario, version, "two stops");
                        }

                    // Any other failure there still opens a complete version, at once.
                    using (var world = scenario.Build())
                    {
                        FakeHost host = scenario.Host(world);
                        Require(world.Start(host, stop, () => new InvalidOperationException()) &&
                            (world.Version == "1" || world.Version == "2") && host.Started.Count > 0 &&
                            host.Started.Last() == world.Version,
                            scenario.Name + ": failure after " + after + " still opens");
                        Require(world.Start(scenario.Host(world)) &&
                            (world.Version == "1" || world.Version == "2"), "usable after a failure");
                    }
                }
                Console.WriteLine("OK: " + scenario.Name + ": " + count + " stops, " + twice +
                    " double stops, " + count + " failures");
            }
        }
    }
}
