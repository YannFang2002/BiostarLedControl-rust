// Test telemetry from Windows PSAPI. PrivateUsage and PrivateWorkingSetSize are different.
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
[StructLayout(LayoutKind.Sequential)]
public struct LedProcessCounters {
    public uint cb, PageFaultCount;
    public UIntPtr PeakWorkingSetSize, WorkingSetSize, QuotaPeakPagedPoolUsage, QuotaPagedPoolUsage,
        QuotaPeakNonPagedPoolUsage, QuotaNonPagedPoolUsage, PagefileUsage, PeakPagefileUsage,
        PrivateUsage, PrivateWorkingSetSize;
    public ulong SharedCommitUsage;
    [DllImport("psapi.dll",SetLastError=true)]
    private static extern bool GetProcessMemoryInfo(IntPtr handle,ref LedProcessCounters counters,uint bytes);
    public static ulong ReadPrivateWorkingSet(IntPtr handle){
        var counters=new LedProcessCounters{cb=(uint)Marshal.SizeOf(typeof(LedProcessCounters))};
        if(!GetProcessMemoryInfo(handle,ref counters,counters.cb))throw new Win32Exception(Marshal.GetLastWin32Error());
        return counters.PrivateWorkingSetSize.ToUInt64();
    }
}
