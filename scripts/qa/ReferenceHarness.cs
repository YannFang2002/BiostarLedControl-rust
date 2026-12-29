// QA fixture only. Compiled into the isolated WPF reference, never distributed.
global using System.IO;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;

namespace BiostarLedControl.Desktop;

internal sealed record BoardDiagnostics(string Model, string BiosVersion, bool VividRunning)
{
    public static BoardDiagnostics Read() => new("B650MP-E PRO", "5.41", false);
}

internal sealed class LedController
{
    public static int Transactions, Dual, Writes;
    private static readonly byte[] Registers = new byte[256];
    static LedController()
    {
        Registers[0x97] = 0x26;
        new byte[] {0xad,0x91,0xff,0x81}.CopyTo(Registers,0x9c);
        new byte[] {0x89,0x2b,0xb5,0xff}.CopyTo(Registers,0xa4);
    }
    public LedController(BoardDiagnostics board) {}
    public static bool IsAdministrator() => true;
    public static string? GetCompatibilityError(BoardDiagnostics board) => null;
    public LedState Read(LedZone zone) => HeaderRegisters.Read(zone, reg => Registers[reg]);
    public Dictionary<LedZone,LedState> Apply(IReadOnlyDictionary<LedZone,RgbColor?> colors)
    {
        Interlocked.Increment(ref Transactions);
        if (colors.Count == 2) Interlocked.Increment(ref Dual);
        return HeaderRegisters.Apply(colors, reg => Registers[reg], (reg, value) => {
            Registers[reg]=value;
            Interlocked.Increment(ref Writes);
        });
    }
}

internal static class StartupSettings { public const string LaunchArgument = "--startup"; }
public class SettingsWindow : System.Windows.Window { internal Task PendingChange => Task.CompletedTask; }

public partial class App
{
    private static string Fixture => Environment.GetEnvironmentVariable("BIOSTAR_LED_PROTOTYPE_CONFIG") ?? throw new InvalidOperationException();
    private void Report(string stage)
    {
        var zone=_playback.SelectedZone;
        var profile=_playback.GetSaved(zone);
        Console.WriteLine($"{stage} {LedController.Transactions} {LedController.Dual} {LedController.Writes} -1 {(_playback.Connected?1:0)} {_playback.PlayingCount} {zone.Id} {profile?.Scene.Color} {profile?.Scene.Effect} {(_playback.ProfileWarning is null?0:1)}");
    }
    private async Task RunTestAsync()
    {
        Report("ready");
        for (;;)
        {
            var command = await Task.Run(Console.ReadLine);
            switch(command)
            {
                case "hide": MainWindow?.Close(); Report("closed"); break;
                case "status": Report("status"); break;
                case "capture":
                    var client=(System.Windows.FrameworkElement)(MainWindow?.Content ?? throw new InvalidOperationException());
                    var dpi=VisualTreeHelper.GetDpi(client);
                    var bmp=new RenderTargetBitmap((int)Math.Ceiling(client.ActualWidth*dpi.DpiScaleX), (int)Math.Ceiling(client.ActualHeight*dpi.DpiScaleY),dpi.PixelsPerInchX,dpi.PixelsPerInchY,PixelFormats.Pbgra32);
                    bmp.Render(client);
                    var encoder=new PngBitmapEncoder();
                    encoder.Frames.Add(BitmapFrame.Create(bmp));
                    using(var file=File.Create(Path.Combine(Path.GetDirectoryName(Fixture)!,"frame.png"))) encoder.Save(file);
                    Console.WriteLine("captured"); break;
                case "roundtrip":
                    foreach(var zone in LedZone.All)
                    {
                        var profiles = new LightingProfiles(Fixture);
                        if (profiles.Reload() is not null || profiles.Get(zone) is not { } saved || await profiles.RememberAsync(zone,saved) is not null)
                            throw new InvalidDataException("Reference failed to read and write fixture");
                    }
                    Report("roundtrip"); break;
                default: await ExitAsync(); return;
            }
        }
    }
}
