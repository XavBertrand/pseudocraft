using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Threading;

namespace PseudoCraft.Prerequisites
{
    internal static partial class Tests
    {
        private static void Expect(bool condition, string name)
        {
            if (!condition) throw new Exception("Test failed: " + name);
            Console.WriteLine("OK: " + name);
        }

        internal static int Main()
        {
            var floor = new Version(14, 44, 35211, 0);
            Expect(Check.CrtStatus(new[] { floor, floor, floor, floor }, floor) == Status.Ready, "x64 CRT floor");
            Expect(Check.CrtStatus(new[] { floor, floor, null, floor }, floor) == Status.Missing, "missing CRT DLL");
            Expect(Check.CrtStatus(new[] { floor, floor, new Version(14, 40, 1000, 0), floor }, floor) ==
                Status.Incompatible, "older CRT DLL");
            Expect(Check.CrtStatus(new[] { floor, floor, new Version(0, 0), floor }, floor) ==
                Status.Incompatible, "wrong CRT PE architecture");

            const int webFloor = 3485;
            Expect(Check.WebStatus(new[] { "140.0.3485.0" }, webFloor, v => true) ==
                Status.Ready, "WebView2 exact SDK build");
            Expect(Check.WebStatus(new[] { "140.0.3484.90", "141.0.3500.0" }, webFloor, v => true) ==
                Status.Ready, "compatible backup WebView2");
            Expect(Check.WebStatus(new[] { null, "0.0.0.0" }, webFloor, v => true) ==
                Status.Missing, "missing WebView2");
            Expect(Check.WebStatus(new[] { "140.0.3484.90" }, webFloor, v => true) ==
                Status.Incompatible, "old WebView2");
            Expect(Check.WebStatus(new[] { "140.0.3485" }, webFloor, v => true) ==
                Status.Incompatible, "invalid version does not throw");
            Expect(Check.WebStatus(new[] { "140.0.3485.90" }, webFloor, v => false) ==
                Status.Incompatible, "wrong architecture, stale registration or mismatched file version");

            byte[] minimalPe = new byte[128];
            minimalPe[0] = 0x4d; minimalPe[1] = 0x5a;
            minimalPe[0x3c] = 64;
            minimalPe[64] = 0x50; minimalPe[65] = 0x45;
            minimalPe[68] = 0x4c; minimalPe[69] = 0x01;
            string temporary = Path.GetTempFileName();
            try
            {
                File.WriteAllBytes(temporary, minimalPe);
                Expect(Check.X64FileVersion(temporary) == new Version(0, 0), "reject x86 PE");
                minimalPe[0x3c] = 255;
                File.WriteAllBytes(temporary, minimalPe);
                Expect(Check.X64FileVersion(temporary) == new Version(0, 0), "reject invalid PE offset");
            }
            finally { File.Delete(temporary); }

            var failure = new Result(Status.Missing, Status.Incompatible);
            string fr = Messages.Describe(failure, true), en = Messages.Describe(failure, false);
            Expect(fr.Contains("manquant") && fr.Contains("incompatible") &&
                fr.Contains("ne télécharge") && en.Contains("missing") && en.Contains("incompatible") &&
                en.Contains("does not download"), "French and English diagnostic");
            Expect(Messages.CrtDocs == "https://aka.ms/vs/17/release/vc_redist.x64.exe" &&
                Messages.WebDocs.StartsWith("https://learn.microsoft.com/"), "only official Microsoft links");
            Expect(fr.Contains("64 bits (x64), pas x86") && en.Contains("(x64) version, not x86"), "the x64 runtime");
            SwapTests();
            return 0;
        }
    }
}
