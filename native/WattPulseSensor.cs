using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Diagnostics.Eventing.Reader;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.IO;
using System.Linq;
using System.Management;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Web.Script.Serialization;

namespace WattPulseSensor
{
    internal static class NativeMethods
    {
        // --- PDH (Windows Performance Data Helper) ---
        public const uint PDH_FMT_DOUBLE = 0x00000200;
        public const uint PDH_MORE_DATA = 0x800007D2;

        [StructLayout(LayoutKind.Sequential)]
        public struct PDH_FMT_COUNTERVALUE
        {
            public uint CStatus;
            public double DoubleValue;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct PDH_FMT_COUNTERVALUE_ITEM_W
        {
            public IntPtr szName;
            public PDH_FMT_COUNTERVALUE FmtValue;
        }

        [DllImport("pdh.dll", CharSet = CharSet.Unicode)]
        public static extern uint PdhOpenQuery(string szDataSource, IntPtr dwUserData, out IntPtr phQuery);

        [DllImport("pdh.dll", CharSet = CharSet.Unicode)]
        public static extern uint PdhAddEnglishCounterW(IntPtr hQuery, string szFullCounterPath, IntPtr dwUserData, out IntPtr phCounter);

        [DllImport("pdh.dll")]
        public static extern uint PdhCollectQueryData(IntPtr hQuery);

        [DllImport("pdh.dll")]
        public static extern uint PdhGetFormattedCounterValue(IntPtr hCounter, uint dwFormat, out uint lpdwType, out PDH_FMT_COUNTERVALUE pValue);

        [DllImport("pdh.dll", CharSet = CharSet.Unicode)]
        public static extern uint PdhGetFormattedCounterArrayW(IntPtr hCounter, uint dwFormat, ref uint lpdwBufferSize, ref uint lpdwItemCount, IntPtr itemBuffer);

        [DllImport("pdh.dll")]
        public static extern uint PdhCloseQuery(IntPtr hQuery);

        // --- NVML (NVIDIA Management Library) ---
        [StructLayout(LayoutKind.Sequential)]
        public struct NvmlUtilization
        {
            public uint gpu;
            public uint memory;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct NvmlMemory
        {
            public ulong total;
            public ulong free;
            public ulong used;
        }

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        public static extern IntPtr LoadLibrary(string lpFileName);

        [DllImport("kernel32.dll", CharSet = CharSet.Ansi, SetLastError = true)]
        public static extern IntPtr GetProcAddress(IntPtr hModule, string procName);

        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        public delegate int NvmlInitDelegate();
        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        public delegate int NvmlShutdownDelegate();
        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        public delegate int NvmlDeviceGetCountDelegate(out uint count);
        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        public delegate int NvmlDeviceGetHandleByIndexDelegate(uint index, out IntPtr device);
        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        public delegate int NvmlDeviceGetNameDelegate(IntPtr device, StringBuilder name, uint length);
        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        public delegate int NvmlDeviceGetPowerUsageDelegate(IntPtr device, out uint powerMw);
        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        public delegate int NvmlDeviceGetPowerLimitDelegate(IntPtr device, out uint limitMw);
        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        public delegate int NvmlDeviceGetUtilizationDelegate(IntPtr device, out NvmlUtilization utilization);
        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        public delegate int NvmlDeviceGetTemperatureDelegate(IntPtr device, uint sensorType, out uint temp);
        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        public delegate int NvmlDeviceGetMemoryInfoDelegate(IntPtr device, out NvmlMemory memory);
        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        public delegate int NvmlDeviceGetFanSpeedDelegate(IntPtr device, out uint speed);
        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        public delegate int NvmlDeviceGetClockInfoDelegate(IntPtr device, uint clockType, out uint clockMHz);

        // --- User32 / Input / Foreground Window / Memory ---
        [StructLayout(LayoutKind.Sequential)]
        public struct LASTINPUTINFO
        {
            public uint cbSize;
            public uint dwTime;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct POINT
        {
            public int X;
            public int Y;
        }

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Auto)]
        public struct MEMORYSTATUSEX
        {
            public uint dwLength;
            public uint dwMemoryLoad;
            public ulong ullTotalPhys;
            public ulong ullAvailPhys;
            public ulong ullTotalPageFile;
            public ulong ullAvailPageFile;
            public ulong ullTotalVirtual;
            public ulong ullAvailVirtual;
            public ulong ullAvailExtendedVirtual;
        }

        [DllImport("kernel32.dll", CharSet = CharSet.Auto, SetLastError = true)]
        public static extern bool GlobalMemoryStatusEx(ref MEMORYSTATUSEX lpBuffer);

        [DllImport("user32.dll")]
        public static extern bool GetLastInputInfo(ref LASTINPUTINFO plii);

        [DllImport("user32.dll")]
        public static extern bool GetCursorPos(out POINT lpPoint);

        [DllImport("user32.dll")]
        public static extern short GetAsyncKeyState(int vKey);

        public const int VK_MENU = 0x12; // Alt key

        [DllImport("user32.dll")]
        public static extern IntPtr GetForegroundWindow();

        [DllImport("user32.dll", SetLastError = true)]
        public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        public static extern int GetWindowText(IntPtr hWnd, StringBuilder lpString, int nMaxCount);

        public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

        [DllImport("user32.dll")]
        public static extern bool EnumChildWindows(IntPtr hWndParent, EnumWindowsProc lpEnumFunc, IntPtr lParam);

        [DllImport("kernel32.dll", SetLastError = true)]
        public static extern IntPtr OpenProcess(uint dwDesiredAccess, bool bInheritHandle, uint dwProcessId);

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        public static extern bool QueryFullProcessImageName(IntPtr hProcess, uint dwFlags, StringBuilder lpExeName, ref uint lpdwSize);

        [DllImport("kernel32.dll", SetLastError = true)]
        public static extern bool CloseHandle(IntPtr hObject);

        // --- Process Power Throttling (Windows 11 Efficiency Mode / EcoQoS) & Suspend/Resume ---
        [StructLayout(LayoutKind.Sequential)]
        public struct PROCESS_POWER_THROTTLING_STATE
        {
            public uint Version;
            public uint ControlMask;
            public uint StateMask;
        }

        public const uint PROCESS_POWER_THROTTLING_CURRENT_VERSION = 1;
        public const uint PROCESS_POWER_THROTTLING_EXECUTION_SPEED = 0x1;
        public const int ProcessPowerThrottling = 4;
        public const uint PROCESS_SET_INFORMATION = 0x0200;
        public const uint PROCESS_SUSPEND_RESUME = 0x0800;

        [DllImport("kernel32.dll", SetLastError = true)]
        public static extern bool SetProcessInformation(
            IntPtr hProcess,
            int ProcessInformationClass,
            ref PROCESS_POWER_THROTTLING_STATE ProcessInformation,
            uint ProcessInformationSize);

        [DllImport("ntdll.dll")]
        public static extern int NtSuspendProcess(IntPtr ProcessHandle);

        [DllImport("ntdll.dll")]
        public static extern int NtResumeProcess(IntPtr ProcessHandle);

        // --- Display Refresh Rate & Monitor Power ---
        public const uint DM_DISPLAYFREQUENCY = 0x00400000;
        public const uint CDS_UPDATEREGISTRY = 0x00000001;
        public const int DISP_CHANGE_SUCCESSFUL = 0;

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        public static extern int ChangeDisplaySettingsEx(
            string lpszDeviceName,
            ref DEVMODE lpDevMode,
            IntPtr hwnd,
            uint dwflags,
            IntPtr lParam);

        [DllImport("user32.dll")]
        public static extern bool PostMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);

        [DllImport("user32.dll")]
        public static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);

        [DllImport("user32.dll")]
        public static extern int GetSystemMetrics(int nIndex);

        [DllImport("powrprof.dll", SetLastError = true)]
        public static extern bool SetSuspendState(bool hibernate, bool forceCritical, bool disableWakeEvent);

        [DllImport("powrprof.dll")]
        public static extern uint PowerGetActiveScheme(IntPtr UserRootPowerKey, out IntPtr ActivePolicyGuid);

        [DllImport("kernel32.dll")]
        public static extern IntPtr LocalFree(IntPtr hMem);

        [DllImport("kernel32.dll")]
        public static extern IntPtr GetCurrentProcess();

        [DllImport("psapi.dll")]
        public static extern bool EmptyWorkingSet(IntPtr hProcess);

        public const uint WM_SYSCOMMAND = 0x0112;
        public const int SC_MONITORPOWER = 0xF170;

        public const uint PROCESS_QUERY_LIMITED_INFORMATION = 0x1000;

        // --- SetupAPI for PnP / BusReportedDeviceDesc / Bluetooth Connected & Battery ---
        public const uint DIGCF_PRESENT = 0x00000002;
        public const uint DIGCF_ALLCLASSES = 0x00000004;

        [StructLayout(LayoutKind.Sequential)]
        public struct SP_DEVINFO_DATA
        {
            public uint cbSize;
            public Guid ClassGuid;
            public uint DevInst;
            public IntPtr Reserved;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct DEVPROPKEY
        {
            public Guid fmtid;
            public uint pid;
        }

        [DllImport("setupapi.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        public static extern IntPtr SetupDiGetClassDevs(IntPtr ClassGuid, string Enumerator, IntPtr hwndParent, uint Flags);

        [DllImport("setupapi.dll", SetLastError = true)]
        public static extern bool SetupDiEnumDeviceInfo(IntPtr DeviceInfoSet, uint MemberIndex, ref SP_DEVINFO_DATA DeviceInfoData);

        [DllImport("setupapi.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        public static extern bool SetupDiGetDeviceInstanceId(IntPtr DeviceInfoSet, ref SP_DEVINFO_DATA DeviceInfoData, StringBuilder DeviceInstanceId, uint DeviceInstanceIdSize, out uint RequiredSize);

        [DllImport("setupapi.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        public static extern bool SetupDiGetDevicePropertyW(IntPtr DeviceInfoSet, ref SP_DEVINFO_DATA DeviceInfoData, ref DEVPROPKEY PropertyKey, out uint PropertyType, byte[] PropertyBuffer, uint PropertyBufferSize, out uint RequiredSize, uint Flags);

        [DllImport("setupapi.dll", SetLastError = true)]
        public static extern bool SetupDiDestroyDeviceInfoList(IntPtr DeviceInfoSet);

        // Well-known DEVPROPKEYs
        public static DEVPROPKEY DEVPKEY_Device_FriendlyName = new DEVPROPKEY { fmtid = new Guid("a45c254e-df1c-4efd-8020-67d146a850e0"), pid = 14 };
        public static DEVPROPKEY DEVPKEY_Device_DeviceDesc = new DEVPROPKEY { fmtid = new Guid("a45c254e-df1c-4efd-8020-67d146a850e0"), pid = 2 };
        public static DEVPROPKEY DEVPKEY_Device_Manufacturer = new DEVPROPKEY { fmtid = new Guid("a45c254e-df1c-4efd-8020-67d146a850e0"), pid = 13 };
        public static DEVPROPKEY DEVPKEY_Device_Class = new DEVPROPKEY { fmtid = new Guid("a45c254e-df1c-4efd-8020-67d146a850e0"), pid = 9 };
        public static DEVPROPKEY DEVPKEY_Device_BusReportedDeviceDesc = new DEVPROPKEY { fmtid = new Guid("540b947e-8b40-45bc-a8a2-6a0b894cbda2"), pid = 4 };
        public static DEVPROPKEY DEVPKEY_Aep_IsConnected = new DEVPROPKEY { fmtid = new Guid("83da6326-97a6-4088-9453-a1923f573b29"), pid = 15 };
        public static DEVPROPKEY DEVPKEY_Bluetooth_Battery = new DEVPROPKEY { fmtid = new Guid("104ea319-6ee2-4701-bd47-8ddbf425bbe5"), pid = 2 };

        // --- XInput (Controller live activity) ---
        [StructLayout(LayoutKind.Sequential)]
        public struct XINPUT_GAMEPAD
        {
            public ushort wButtons;
            public byte bLeftTrigger;
            public byte bRightTrigger;
            public short sThumbLX;
            public short sThumbLY;
            public short sThumbRX;
            public short sThumbRY;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct XINPUT_STATE
        {
            public uint dwPacketNumber;
            public XINPUT_GAMEPAD Gamepad;
        }

        [DllImport("xinput1_4.dll", EntryPoint = "XInputGetState")]
        public static extern uint XInputGetState(uint dwUserIndex, out XINPUT_STATE pState);

        // --- Display / DDC/CI Monitor Brightness ---
        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        public struct DISPLAY_DEVICE
        {
            public int cb;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)]
            public string DeviceName;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)]
            public string DeviceString;
            public uint StateFlags;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)]
            public string DeviceID;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)]
            public string DeviceKey;
        }

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        public struct DEVMODE
        {
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)]
            public string dmDeviceName;
            public ushort dmSpecVersion;
            public ushort dmDriverVersion;
            public ushort dmSize;
            public ushort dmDriverExtra;
            public uint dmFields;
            public int dmPositionX;
            public int dmPositionY;
            public uint dmDisplayOrientation;
            public uint dmDisplayFixedOutput;
            public short dmColor;
            public short dmDuplex;
            public short dmYResolution;
            public short dmTTOption;
            public short dmCollate;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)]
            public string dmFormName;
            public ushort dmLogPixels;
            public uint dmBitsPerPel;
            public uint dmPelsWidth;
            public uint dmPelsHeight;
            public uint dmDisplayFlags;
            public uint dmDisplayFrequency;
            public uint dmICMMethod;
            public uint dmICMIntent;
            public uint dmMediaType;
            public uint dmDitherType;
            public uint dmReserved1;
            public uint dmReserved2;
            public uint dmPanningWidth;
            public uint dmPanningHeight;
        }

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        public struct PHYSICAL_MONITOR
        {
            public IntPtr hPhysicalMonitor;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)]
            public string szPhysicalMonitorDescription;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct RECT
        {
            public int left, top, right, bottom;
        }

        public delegate bool MonitorEnumProc(IntPtr hMonitor, IntPtr hdcMonitor, ref RECT lprcMonitor, IntPtr dwData);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        public static extern bool EnumDisplayDevices(string lpDevice, uint iDevNum, ref DISPLAY_DEVICE lpDisplayDevice, uint dwFlags);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        public static extern bool EnumDisplaySettings(string lpszDeviceName, int iModeNum, ref DEVMODE lpDevMode);

        [DllImport("user32.dll")]
        public static extern bool EnumDisplayMonitors(IntPtr hdc, IntPtr lprcClip, MonitorEnumProc lpfnEnum, IntPtr dwData);

        [DllImport("dxva2.dll", SetLastError = true)]
        public static extern bool GetNumberOfPhysicalMonitorsFromHMONITOR(IntPtr hMonitor, out uint pdwNumberOfPhysicalMonitors);

        [DllImport("dxva2.dll", SetLastError = true)]
        public static extern bool GetPhysicalMonitorsFromHMONITOR(IntPtr hMonitor, uint dwPhysicalMonitorArraySize, [Out] PHYSICAL_MONITOR[] pPhysicalMonitorArray);

        [DllImport("dxva2.dll", SetLastError = true)]
        public static extern bool GetMonitorBrightness(IntPtr hMonitor, out uint pdwMinimumBrightness, out uint pdwCurrentBrightness, out uint pdwMaximumBrightness);

        [DllImport("dxva2.dll", SetLastError = true)]
        public static extern bool DestroyPhysicalMonitors(uint dwPhysicalMonitorArraySize, PHYSICAL_MONITOR[] pPhysicalMonitorArray);

        // --- USB Hub IOCTL for real bMaxPower reading ---
        public const uint GENERIC_WRITE = 0x40000000;
        public const uint FILE_SHARE_READ = 0x00000001;
        public const uint FILE_SHARE_WRITE = 0x00000002;
        public const uint OPEN_EXISTING = 3;
        public const uint IOCTL_USB_GET_NODE_INFORMATION = 0x00220408;
        public const uint IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX = 0x00220448;

        public static readonly Guid GUID_DEVINTERFACE_USB_HUB = new Guid("f18a0e88-c30c-11d0-8815-00a0c906bed8");
        public const uint DIGCF_DEVICEINTERFACE = 0x00000010;

        [StructLayout(LayoutKind.Sequential)]
        public struct SP_DEVICE_INTERFACE_DATA
        {
            public uint cbSize;
            public Guid InterfaceClassGuid;
            public uint Flags;
            public IntPtr Reserved;
        }

        [DllImport("setupapi.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        public static extern IntPtr SetupDiGetClassDevs(ref Guid ClassGuid, string Enumerator, IntPtr hwndParent, uint Flags);

        [DllImport("setupapi.dll", SetLastError = true)]
        public static extern bool SetupDiEnumDeviceInterfaces(IntPtr DeviceInfoSet, IntPtr DeviceInfoData, ref Guid InterfaceClassGuid, uint MemberIndex, ref SP_DEVICE_INTERFACE_DATA DeviceInterfaceData);

        [DllImport("setupapi.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        public static extern bool SetupDiGetDeviceInterfaceDetailW(IntPtr DeviceInfoSet, ref SP_DEVICE_INTERFACE_DATA DeviceInterfaceData, IntPtr DeviceInterfaceDetailData, uint DeviceInterfaceDetailDataSize, out uint RequiredSize, IntPtr DeviceInfoData);

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        public static extern IntPtr CreateFileW(string lpFileName, uint dwDesiredAccess, uint dwShareMode, IntPtr lpSecurityAttributes, uint dwCreationDisposition, uint dwFlagsAndAttributes, IntPtr hTemplateFile);

        [DllImport("kernel32.dll", SetLastError = true)]
        public static extern bool DeviceIoControl(IntPtr hDevice, uint dwIoControlCode, byte[] lpInBuffer, uint nInBufferSize, byte[] lpOutBuffer, uint nOutBufferSize, out uint lpBytesReturned, IntPtr lpOverlapped);
    }

    internal class NvmlReader : IDisposable
    {
        private IntPtr _lib = IntPtr.Zero;
        private bool _initialized;
        private IntPtr _device = IntPtr.Zero;
        private NativeMethods.NvmlShutdownDelegate _shutdown;
        private NativeMethods.NvmlDeviceGetPowerUsageDelegate _getPower;
        private NativeMethods.NvmlDeviceGetPowerLimitDelegate _getPowerLimit;
        private NativeMethods.NvmlDeviceGetUtilizationDelegate _getUtil;
        private NativeMethods.NvmlDeviceGetTemperatureDelegate _getTemp;
        private NativeMethods.NvmlDeviceGetMemoryInfoDelegate _getMem;
        private NativeMethods.NvmlDeviceGetFanSpeedDelegate _getFan;
        private NativeMethods.NvmlDeviceGetClockInfoDelegate _getClock;

        public bool Available { get; private set; }
        public string Name { get; private set; }
        public double PowerLimitW { get; private set; }

        public NvmlReader()
        {
            string[] paths = {
                Path.Combine(Environment.SystemDirectory, "nvml.dll"),
                @"C:\Program Files\NVIDIA Corporation\NVSMI\nvml.dll"
            };
            foreach (var p in paths)
            {
                if (File.Exists(p))
                {
                    _lib = NativeMethods.LoadLibrary(p);
                    if (_lib != IntPtr.Zero) break;
                }
            }
            if (_lib == IntPtr.Zero) return;

            try
            {
                var init = GetDelegate<NativeMethods.NvmlInitDelegate>("nvmlInit_v2")
                           ?? GetDelegate<NativeMethods.NvmlInitDelegate>("nvmlInit");
                _shutdown = GetDelegate<NativeMethods.NvmlShutdownDelegate>("nvmlShutdown");
                var getCount = GetDelegate<NativeMethods.NvmlDeviceGetCountDelegate>("nvmlDeviceGetCount_v2");
                var getHandle = GetDelegate<NativeMethods.NvmlDeviceGetHandleByIndexDelegate>("nvmlDeviceGetHandleByIndex_v2");
                var getName = GetDelegate<NativeMethods.NvmlDeviceGetNameDelegate>("nvmlDeviceGetName");
                _getPower = GetDelegate<NativeMethods.NvmlDeviceGetPowerUsageDelegate>("nvmlDeviceGetPowerUsage");
                _getPowerLimit = GetDelegate<NativeMethods.NvmlDeviceGetPowerLimitDelegate>("nvmlDeviceGetEnforcedPowerLimit")
                                 ?? GetDelegate<NativeMethods.NvmlDeviceGetPowerLimitDelegate>("nvmlDeviceGetPowerManagementLimit");
                _getUtil = GetDelegate<NativeMethods.NvmlDeviceGetUtilizationDelegate>("nvmlDeviceGetUtilizationRates");
                _getTemp = GetDelegate<NativeMethods.NvmlDeviceGetTemperatureDelegate>("nvmlDeviceGetTemperature");
                _getMem = GetDelegate<NativeMethods.NvmlDeviceGetMemoryInfoDelegate>("nvmlDeviceGetMemoryInfo");
                _getFan = GetDelegate<NativeMethods.NvmlDeviceGetFanSpeedDelegate>("nvmlDeviceGetFanSpeed");
                _getClock = GetDelegate<NativeMethods.NvmlDeviceGetClockInfoDelegate>("nvmlDeviceGetClockInfo");

                if (init == null || getCount == null || getHandle == null || init() != 0) return;
                _initialized = true;

                uint count;
                if (getCount(out count) != 0 || count == 0) return;
                if (getHandle(0, out _device) != 0 || _device == IntPtr.Zero) return;

                var sb = new StringBuilder(96);
                if (getName != null && getName(_device, sb, 96) == 0) Name = sb.ToString();
                else Name = "NVIDIA GPU";

                uint limitMw;
                if (_getPowerLimit != null && _getPowerLimit(_device, out limitMw) == 0)
                    PowerLimitW = Math.Round(limitMw / 1000.0, 1);

                Available = true;
            }
            catch
            {
                Available = false;
            }
        }

        private T GetDelegate<T>(string name) where T : class
        {
            IntPtr ptr = NativeMethods.GetProcAddress(_lib, name);
            if (ptr == IntPtr.Zero) return null;
            return Marshal.GetDelegateForFunctionPointer(ptr, typeof(T)) as T;
        }

        public bool TryRead(out double watts, out double utilPct, out double memUsedMb, out double memTotalMb, out double tempC, out double fanPct, out double clockMhz)
        {
            watts = 0; utilPct = 0; memUsedMb = 0; memTotalMb = 0; tempC = 0; fanPct = 0; clockMhz = 0;
            if (!Available) return false;
            try
            {
                uint powerMw;
                if (_getPower != null && _getPower(_device, out powerMw) == 0)
                    watts = powerMw / 1000.0;

                NativeMethods.NvmlUtilization u;
                if (_getUtil != null && _getUtil(_device, out u) == 0)
                    utilPct = u.gpu;

                NativeMethods.NvmlMemory m;
                if (_getMem != null && _getMem(_device, out m) == 0)
                {
                    memUsedMb = m.used / (1024.0 * 1024.0);
                    memTotalMb = m.total / (1024.0 * 1024.0);
                }

                uint temp;
                if (_getTemp != null && _getTemp(_device, 0, out temp) == 0)
                    tempC = temp;

                uint fan;
                if (_getFan != null && _getFan(_device, out fan) == 0)
                    fanPct = fan;

                uint clk;
                if (_getClock != null && _getClock(_device, 0, out clk) == 0)
                    clockMhz = clk;

                return watts > 0.05;
            }
            catch
            {
                return false;
            }
        }

        public void Dispose()
        {
            if (_initialized && _shutdown != null)
            {
                try { _shutdown(); } catch { }
            }
        }
    }

    internal class PdhMonitor : IDisposable
    {
        private IntPtr _query = IntPtr.Zero;
        private IntPtr _raplPkg = IntPtr.Zero;
        private IntPtr _raplPp0 = IntPtr.Zero;
        private IntPtr _raplDram = IntPtr.Zero;
        private IntPtr _cpuUtil = IntPtr.Zero;
        private IntPtr _diskTime = IntPtr.Zero;
        private IntPtr _gpuEngine = IntPtr.Zero;

        public bool HasRaplPkg { get; private set; }
        public bool HasRaplDram { get; private set; }

        public PdhMonitor()
        {
            if (NativeMethods.PdhOpenQuery(null, IntPtr.Zero, out _query) != 0) return;

            if (NativeMethods.PdhAddEnglishCounterW(_query, @"\Energy Meter(RAPL_Package0_PKG)\Power", IntPtr.Zero, out _raplPkg) == 0)
                HasRaplPkg = true;
            NativeMethods.PdhAddEnglishCounterW(_query, @"\Energy Meter(RAPL_Package0_PP0)\Power", IntPtr.Zero, out _raplPp0);
            if (NativeMethods.PdhAddEnglishCounterW(_query, @"\Energy Meter(RAPL_Package0_DRAM)\Power", IntPtr.Zero, out _raplDram) == 0)
                HasRaplDram = true;

            if (NativeMethods.PdhAddEnglishCounterW(_query, @"\Processor Information(_Total)\% Processor Utility", IntPtr.Zero, out _cpuUtil) != 0)
                NativeMethods.PdhAddEnglishCounterW(_query, @"\Processor(_Total)\% Processor Time", IntPtr.Zero, out _cpuUtil);

            NativeMethods.PdhAddEnglishCounterW(_query, @"\PhysicalDisk(_Total)\% Disk Time", IntPtr.Zero, out _diskTime);
            NativeMethods.PdhAddEnglishCounterW(_query, @"\GPU Engine(*)\Utilization Percentage", IntPtr.Zero, out _gpuEngine);

            // First prime sample
            NativeMethods.PdhCollectQueryData(_query);
        }

        public void Sample(out double raplPkgW, out double raplCoresW, out double raplDramW, out double cpuUtilPct, out double diskPct, out Dictionary<int, double> gpuByPid)
        {
            raplPkgW = 0; raplCoresW = 0; raplDramW = 0; cpuUtilPct = 0; diskPct = 0;
            gpuByPid = new Dictionary<int, double>();
            if (_query == IntPtr.Zero) return;

            if (NativeMethods.PdhCollectQueryData(_query) != 0) return;

            double v;
            if (_raplPkg != IntPtr.Zero && ReadSingle(_raplPkg, out v) && v > 100)
                raplPkgW = v / 1000.0; // milliwatts -> watts
            if (_raplPp0 != IntPtr.Zero && ReadSingle(_raplPp0, out v) && v > 100)
                raplCoresW = v / 1000.0;
            if (_raplDram != IntPtr.Zero && ReadSingle(_raplDram, out v) && v > 100)
                raplDramW = v / 1000.0;
            if (_cpuUtil != IntPtr.Zero && ReadSingle(_cpuUtil, out v))
                cpuUtilPct = Math.Max(0, Math.Min(100, v));
            if (_diskTime != IntPtr.Zero && ReadSingle(_diskTime, out v))
                diskPct = Math.Max(0, Math.Min(100, v));

            if (_gpuEngine != IntPtr.Zero)
                ReadGpuByPid(_gpuEngine, gpuByPid);
        }

        private bool ReadSingle(IntPtr counter, out double value)
        {
            value = 0;
            uint type;
            NativeMethods.PDH_FMT_COUNTERVALUE val;
            if (NativeMethods.PdhGetFormattedCounterValue(counter, NativeMethods.PDH_FMT_DOUBLE, out type, out val) == 0 && val.CStatus == 0)
            {
                value = val.DoubleValue;
                return true;
            }
            return false;
        }

        private static readonly Regex PidRegex = new Regex(@"pid_(\d+)_", RegexOptions.Compiled | RegexOptions.IgnoreCase);

        private void ReadGpuByPid(IntPtr counter, Dictionary<int, double> gpuByPid)
        {
            uint bufSize = 0, itemCount = 0;
            uint status = NativeMethods.PdhGetFormattedCounterArrayW(counter, NativeMethods.PDH_FMT_DOUBLE, ref bufSize, ref itemCount, IntPtr.Zero);
            if (status != NativeMethods.PDH_MORE_DATA || bufSize == 0 || itemCount == 0) return;

            IntPtr buffer = Marshal.AllocHGlobal((int)bufSize);
            try
            {
                status = NativeMethods.PdhGetFormattedCounterArrayW(counter, NativeMethods.PDH_FMT_DOUBLE, ref bufSize, ref itemCount, buffer);
                if (status != 0) return;

                int structSize = Marshal.SizeOf(typeof(NativeMethods.PDH_FMT_COUNTERVALUE_ITEM_W));
                for (int i = 0; i < itemCount; i++)
                {
                    IntPtr itemPtr = new IntPtr(buffer.ToInt64() + i * structSize);
                    var item = (NativeMethods.PDH_FMT_COUNTERVALUE_ITEM_W)Marshal.PtrToStructure(itemPtr, typeof(NativeMethods.PDH_FMT_COUNTERVALUE_ITEM_W));
                    if (item.FmtValue.CStatus != 0 || item.FmtValue.DoubleValue <= 0.05) continue;
                    string name = Marshal.PtrToStringUni(item.szName);
                    if (string.IsNullOrEmpty(name)) continue;
                    var m = PidRegex.Match(name);
                    if (!m.Success) continue;
                    int pid;
                    if (!int.TryParse(m.Groups[1].Value, out pid)) continue;

                    double cur;
                    gpuByPid.TryGetValue(pid, out cur);
                    gpuByPid[pid] = Math.Min(100.0, cur + item.FmtValue.DoubleValue);
                }
            }
            finally
            {
                Marshal.FreeHGlobal(buffer);
            }
        }

        public void Dispose()
        {
            if (_query != IntPtr.Zero) NativeMethods.PdhCloseQuery(_query);
        }
    }

    internal class MonitorSpec
    {
        public string Id;
        public string Name;
        public int Width;
        public int Height;
        public int RefreshHz;
        public double DiagonalInches;
        public int? BrightnessPct;
        public bool IsPrimary;
    }

    internal class PeripheralItem
    {
        public string id;
        public string name;
        public string category; // compute | display | peripheral | system
        public string subType;  // cpu | gpu | ram | storage | motherboard | cooling | monitor | controller | keyboard | mouse | audio | rgb | hub | bluetooth | network
        public string connectionType; // PCIe | Internal | DisplayPort/HDMI | USB | Bluetooth | Ethernet/Wi-Fi
        public double watts;
        public double maxWatts;
        public string source; // sensor | usb-spec | estimated
        public string status; // active | idle | standby | disconnected
        public string details;
        public string vidPid;
        public int? batteryPct;
    }

    internal class AppTickItem
    {
        public string appKey;
        public string name;
        public string exeName;
        public string exePath;
        public double watts;
        public double cpuWatts;
        public double gpuWatts;
        public double cpuPct;
        public double gpuPct;
        public double ramMb;
        public bool isForeground;
        public string windowTitle;
        public string iconBase64;
    }

    internal class Program
    {
        private static readonly JavaScriptSerializer Json = new JavaScriptSerializer { MaxJsonLength = int.MaxValue };

        // Static hardware metadata
        private static string _cpuName = "CPU";
        private static int _cpuCores = Environment.ProcessorCount;
        private static int _cpuLogical = Environment.ProcessorCount;
        private static int _cpuMaxMhz = 3000;
        private static double _cpuEstimatedTdp = 65.0;

        private static string _gpuFallbackName = "GPU";
        private static string _boardName = "Motherboard";
        private static int _ramStickCount = 2;
        private static double _ramTotalGb = 16;
        private static string _ramDetails = "DDR4";
        private static List<Tuple<string, string, double>> _drives = new List<Tuple<string, string, double>>(); // name, mediaType, sizeGb
        private static List<MonitorSpec> _monitors = new List<MonitorSpec>();

        // USB bMaxPower lookup (VID_xxxx&PID_xxxx -> mA)
        private static Dictionary<string, int> _usbMaxPowerMa = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);

        // Cached peripherals & adaptive cadence state
        private static List<PeripheralItem> _cachedPeripherals = new List<PeripheralItem>();
        private static List<AppTickItem> _cachedApps = new List<AppTickItem>();
        private static string _cachedFgAppKey = "";
        private static string _cachedFgTitle = "";
        private static string _activeNetDesc = "Network";
        private static DateTime _lastInventoryRefresh = DateTime.MinValue;
        private static DateTime _lastAppScan = DateTime.MinValue;
        private static DateTime _lastMemTrim = DateTime.UtcNow;
        private static volatile bool _dashboardActive = false;
        private static string _activePowerPlan = "balanced";
        private static int _currentRefreshHz = 60;
        private static List<int> _supportedRefreshRates = new List<int>();

        // Per-process CPU delta state
        private static Dictionary<int, TimeSpan> _prevProcCpu = new Dictionary<int, TimeSpan>();
        private static DateTime _prevProcTime = DateTime.UtcNow;

        // Icon cache (exePath -> data:image/png;base64,...) and already-sent tracking
        private static Dictionary<string, string> _iconCache = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        private static HashSet<string> _sentIcons = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        private static Dictionary<string, string> _friendlyNameCache = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);

        // Mouse & input activity tracking
        private static NativeMethods.POINT _prevMouse;
        private static uint[] _prevXInputPackets = new uint[4];
        private static DateTime _lastXInputActivity = DateTime.MinValue;

        private static readonly object _stdoutLock = new object();

        private static void WriteJsonLine(object obj)
        {
            string line = Json.Serialize(obj);
            lock (_stdoutLock)
            {
                Console.WriteLine(line);
                Console.Out.Flush();
            }
        }

        private static void StartAltKeyWatcher()
        {
            var t = new Thread(() =>
            {
                bool prevDown = false;
                while (true)
                {
                    try
                    {
                        bool down = (NativeMethods.GetAsyncKeyState(NativeMethods.VK_MENU) & 0x8000) != 0;
                        if (down != prevDown)
                        {
                            prevDown = down;
                            WriteJsonLine(new Dictionary<string, object>
                            {
                                { "_ctrl", "alt" },
                                { "down", down }
                            });
                        }
                    }
                    catch { }
                    Thread.Sleep(45);
                }
            }) { IsBackground = true };
            t.Start();
        }

        private static void EnableSelfEfficiencyMode()
        {
            try
            {
                // Tell Windows 11 Thread Director to run this background sensor on low-power E-cores
                var throttle = new NativeMethods.PROCESS_POWER_THROTTLING_STATE
                {
                    Version = NativeMethods.PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                    ControlMask = NativeMethods.PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
                    StateMask = NativeMethods.PROCESS_POWER_THROTTLING_EXECUTION_SPEED
                };
                IntPtr self = NativeMethods.GetCurrentProcess();
                NativeMethods.SetProcessInformation(self, NativeMethods.ProcessPowerThrottling, ref throttle, (uint)Marshal.SizeOf(throttle));
                Process.GetCurrentProcess().PriorityClass = ProcessPriorityClass.BelowNormal;
            }
            catch { }
        }

        private static void TrimSelfMemory()
        {
            try
            {
                GC.Collect(2, GCCollectionMode.Optimized, false);
                NativeMethods.EmptyWorkingSet(NativeMethods.GetCurrentProcess());
                _lastMemTrim = DateTime.UtcNow;
            }
            catch { }
        }

        static void Main(string[] args)
        {
            Console.OutputEncoding = Encoding.UTF8;
            if (args != null && args.Length > 0 && args[0].StartsWith("--ctl-", StringComparison.OrdinalIgnoreCase))
            {
                var res = HandleControlCommand(args);
                Console.WriteLine(Json.Serialize(res));
                Console.Out.Flush();
                return;
            }

            bool once = args != null && args.Any(a => a.Equals("--once", StringComparison.OrdinalIgnoreCase));
            bool backfill = args != null && args.Any(a => a.Equals("--history-backfill", StringComparison.OrdinalIgnoreCase));

            if (backfill)
            {
                int daysBack = 30;
                for (int i = 0; i < args.Length - 1; i++)
                {
                    if (args[i].Equals("--days", StringComparison.OrdinalIgnoreCase))
                    {
                        int parsed;
                        if (int.TryParse(args[i + 1], out parsed)) daysBack = Math.Max(1, Math.Min(60, parsed));
                    }
                }
                var hist = CollectWindowsHistoryBackfill(daysBack);
                Console.WriteLine(Json.Serialize(hist));
                Console.Out.Flush();
                return;
            }

            // Read lightweight mode hints ("mode:hud" | "mode:dashboard") and exit gracefully if parent closes stdin
            if (!once)
            {
                EnableSelfEfficiencyMode();
                var stdinWatcher = new Thread(() =>
                {
                    try
                    {
                        string line;
                        while ((line = Console.In.ReadLine()) != null)
                        {
                            string t = line.Trim().ToLowerInvariant();
                            if (t == "mode:dashboard") _dashboardActive = true;
                            else if (t == "mode:hud") _dashboardActive = false;
                            else if (t == "refresh") _lastInventoryRefresh = DateTime.MinValue;
                        }
                    }
                    catch { }
                    Environment.Exit(0);
                }) { IsBackground = true };
                stdinWatcher.Start();
            }

            LoadStaticHardware();
            RefreshInventory();
            if (!once)
            {
                StartAltKeyWatcher();
                TrimSelfMemory();
            }

            using (var nvml = new NvmlReader())
            using (var pdh = new PdhMonitor())
            {
                PrimeProcessCpu();
                Thread.Sleep(400);

                while (true)
                {
                    var sw = Stopwatch.StartNew();
                    try
                    {
                        double invInterval = _dashboardActive ? 20.0 : 60.0;
                        if ((DateTime.UtcNow - _lastInventoryRefresh).TotalSeconds >= invInterval)
                        {
                            RefreshInventory();
                        }

                        var payload = CollectTick(nvml, pdh);
                        WriteJsonLine(payload);

                        if (!once && (DateTime.UtcNow - _lastMemTrim).TotalSeconds >= 180)
                        {
                            TrimSelfMemory();
                        }
                    }
                    catch (Exception ex)
                    {
                        Console.Error.WriteLine("[WattPulseSensor] Tick error: " + ex.Message);
                    }

                    if (once) break;
                    int targetPeriodMs = _dashboardActive ? 1250 : 2000;
                    int waitMs = Math.Max(200, targetPeriodMs - (int)sw.ElapsedMilliseconds);
                    Thread.Sleep(waitMs);
                }
            }
        }

        private static void LoadStaticHardware()
        {
            try
            {
                using (var s = new ManagementObjectSearcher("SELECT Name, NumberOfCores, NumberOfLogicalProcessors, MaxClockSpeed FROM Win32_Processor"))
                {
                    foreach (ManagementObject obj in s.Get())
                    {
                        _cpuName = (obj["Name"] ?? "CPU").ToString().Trim();
                        _cpuCores = Convert.ToInt32(obj["NumberOfCores"] ?? Environment.ProcessorCount);
                        _cpuLogical = Convert.ToInt32(obj["NumberOfLogicalProcessors"] ?? Environment.ProcessorCount);
                        _cpuMaxMhz = Convert.ToInt32(obj["MaxClockSpeed"] ?? 3000);
                        _cpuEstimatedTdp = InferCpuTdp(_cpuName);
                        break;
                    }
                }
            }
            catch { }

            try
            {
                using (var s = new ManagementObjectSearcher("SELECT Name FROM Win32_VideoController"))
                {
                    foreach (ManagementObject obj in s.Get())
                    {
                        string n = (obj["Name"] ?? "").ToString().Trim();
                        if (!string.IsNullOrEmpty(n) && !n.Contains("Microsoft Basic"))
                        {
                            _gpuFallbackName = n;
                            break;
                        }
                    }
                }
            }
            catch { }

            try
            {
                using (var s = new ManagementObjectSearcher("SELECT Manufacturer, Product FROM Win32_BaseBoard"))
                {
                    foreach (ManagementObject obj in s.Get())
                    {
                        string m = (obj["Manufacturer"] ?? "").ToString().Trim();
                        string p = (obj["Product"] ?? "").ToString().Trim();
                        _boardName = (m + " " + p).Trim();
                        if (string.IsNullOrEmpty(_boardName)) _boardName = "Motherboard";
                        break;
                    }
                }
            }
            catch { }

            try
            {
                int sticks = 0;
                ulong totalBytes = 0;
                int speed = 0;
                int memType = 0;
                using (var s = new ManagementObjectSearcher("SELECT Capacity, Speed, SMBIOSMemoryType FROM Win32_PhysicalMemory"))
                {
                    foreach (ManagementObject obj in s.Get())
                    {
                        sticks++;
                        totalBytes += Convert.ToUInt64(obj["Capacity"] ?? 0UL);
                        speed = Math.Max(speed, Convert.ToInt32(obj["Speed"] ?? 0));
                        memType = Convert.ToInt32(obj["SMBIOSMemoryType"] ?? 0);
                    }
                }
                if (sticks > 0)
                {
                    _ramStickCount = sticks;
                    _ramTotalGb = Math.Round(totalBytes / (1024.0 * 1024.0 * 1024.0), 0);
                    string ddr = memType == 34 ? "DDR5" : (memType == 26 ? "DDR4" : (speed >= 4000 ? "DDR5" : "DDR4"));
                    _ramDetails = string.Format("{0}×{1} GB {2}-{3}", sticks, Math.Round(_ramTotalGb / sticks, 0), ddr, speed > 0 ? speed : 3200);
                }
            }
            catch { }

            try
            {
                _drives.Clear();
                using (var s = new ManagementObjectSearcher(@"root\Microsoft\Windows\Storage", "SELECT FriendlyName, MediaType, BusType, Size FROM MSFT_PhysicalDisk"))
                {
                    foreach (ManagementObject obj in s.Get())
                    {
                        string name = (obj["FriendlyName"] ?? "Disk").ToString().Trim();
                        int media = Convert.ToInt32(obj["MediaType"] ?? 0);
                        int bus = Convert.ToInt32(obj["BusType"] ?? 0);
                        double gb = Math.Round(Convert.ToUInt64(obj["Size"] ?? 0UL) / 1e9, 0);
                        string kind = bus == 17 ? "NVMe SSD" : (media == 4 ? "SSD" : (media == 3 ? "HDD" : "Storage"));
                        _drives.Add(Tuple.Create(name, kind, gb));
                    }
                }
            }
            catch
            {
                try
                {
                    using (var s = new ManagementObjectSearcher("SELECT Model, Size FROM Win32_DiskDrive"))
                    {
                        foreach (ManagementObject obj in s.Get())
                        {
                            string name = (obj["Model"] ?? "Disk").ToString().Trim();
                            double gb = Math.Round(Convert.ToUInt64(obj["Size"] ?? 0UL) / 1e9, 0);
                            string kind = name.IndexOf("NVMe", StringComparison.OrdinalIgnoreCase) >= 0 || name.IndexOf("SSD", StringComparison.OrdinalIgnoreCase) >= 0 ? "SSD" : "HDD";
                            _drives.Add(Tuple.Create(name, kind, gb));
                        }
                    }
                }
                catch { }
            }
        }

        private static double InferCpuTdp(string name)
        {
            string u = (name ?? "").ToUpperInvariant();
            if (u.Contains("I9-") || u.Contains("ULTRA 9") || u.Contains("RYZEN 9")) return 125.0;
            if (u.Contains("I7-") || u.Contains("ULTRA 7") || u.Contains("RYZEN 7")) return 105.0;
            if (u.Contains("14400") || u.Contains("13400") || u.Contains("12400") || u.Contains("RYZEN 5")) return 65.0;
            if (u.Contains("K") && u.Contains("INTEL")) return 125.0;
            if (u.Contains("U") || u.Contains("P")) return 28.0;
            return 65.0;
        }

        private static void RefreshInventory()
        {
            _lastInventoryRefresh = DateTime.UtcNow;
            QueryUsbHubMaxPower();
            RefreshMonitors();
            RefreshNetwork();
            RefreshPeripherals();
            RefreshSystemPowerState();
        }

        private static void RefreshLivePowerAndHz()
        {
            try
            {
                var cur = new NativeMethods.DEVMODE();
                cur.dmSize = (ushort)Marshal.SizeOf(cur);
                if (NativeMethods.EnumDisplaySettings(null, -1, ref cur) && cur.dmDisplayFrequency >= 50)
                {
                    _currentRefreshHz = (int)cur.dmDisplayFrequency;
                }
            }
            catch { }

            try
            {
                IntPtr guidPtr;
                if (NativeMethods.PowerGetActiveScheme(IntPtr.Zero, out guidPtr) == 0 && guidPtr != IntPtr.Zero)
                {
                    try
                    {
                        Guid g = (Guid)Marshal.PtrToStructure(guidPtr, typeof(Guid));
                        string s = g.ToString().ToLowerInvariant();
                        if (s == "a1841308-3541-4fab-bc81-f71556f20b4a")
                            _activePowerPlan = "saver";
                        else if (s == "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c" || s == "e9a42b02-d5df-448d-aa00-03f14749eb61")
                            _activePowerPlan = "high";
                        else
                            _activePowerPlan = "balanced";
                    }
                    finally { NativeMethods.LocalFree(guidPtr); }
                }
            }
            catch { }
        }

        private static void RefreshSystemPowerState()
        {
            // 1. Supported & current refresh rate of primary display
            try
            {
                var cur = new NativeMethods.DEVMODE();
                cur.dmSize = (ushort)Marshal.SizeOf(cur);
                if (NativeMethods.EnumDisplaySettings(null, -1, ref cur))
                {
                    _currentRefreshHz = (int)cur.dmDisplayFrequency;
                    var hzSet = new SortedSet<int>();
                    var dm = new NativeMethods.DEVMODE();
                    dm.dmSize = (ushort)Marshal.SizeOf(dm);
                    for (int i = 0; NativeMethods.EnumDisplaySettings(null, i, ref dm); i++)
                    {
                        if (dm.dmPelsWidth == cur.dmPelsWidth && dm.dmPelsHeight == cur.dmPelsHeight && dm.dmBitsPerPel == cur.dmBitsPerPel)
                        {
                            hzSet.Add((int)dm.dmDisplayFrequency);
                        }
                    }
                    if (hzSet.Count > 0) _supportedRefreshRates = hzSet.ToList();
                }
            }
            catch { }

            // 2. Active Windows Power Plan via native PowrProf.dll P/Invoke (zero subprocess overhead!)
            try
            {
                IntPtr guidPtr;
                if (NativeMethods.PowerGetActiveScheme(IntPtr.Zero, out guidPtr) == 0 && guidPtr != IntPtr.Zero)
                {
                    try
                    {
                        Guid g = (Guid)Marshal.PtrToStructure(guidPtr, typeof(Guid));
                        string s = g.ToString().ToLowerInvariant();
                        if (s == "a1841308-3541-4fab-bc81-f71556f20b4a")
                            _activePowerPlan = "saver";
                        else if (s == "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c" || s == "e9a42b02-d5df-448d-aa00-03f14749eb61")
                            _activePowerPlan = "high";
                        else
                            _activePowerPlan = "balanced";
                    }
                    finally
                    {
                        NativeMethods.LocalFree(guidPtr);
                    }
                }
            }
            catch { }
        }

        private static Dictionary<string, object> HandleControlCommand(string[] args)
        {
            string cmd = args[0].ToLowerInvariant();
            try
            {
                if (cmd == "--ctl-power-plan" && args.Length >= 2)
                {
                    string plan = args[1].ToLowerInvariant();
                    string guid = plan == "saver"
                        ? "a1841308-3541-4fab-bc81-f71556f20b4a"
                        : plan == "high"
                            ? "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c"
                            : "381b4222-f694-41f0-9685-ff5bb260df2e";

                    var psi = new ProcessStartInfo("powercfg.exe", "/setactive " + guid)
                    {
                        RedirectStandardOutput = true,
                        RedirectStandardError = true,
                        UseShellExecute = false,
                        CreateNoWindow = true
                    };
                    using (var p = Process.Start(psi))
                    {
                        p.WaitForExit(3000);
                        bool ok = p.ExitCode == 0;
                        // Fallback to Balanced if requested plan doesn't exist on a laptop/Modern Standby system
                        if (!ok && plan != "balanced")
                        {
                            using (var fb = Process.Start(new ProcessStartInfo("powercfg.exe", "/setactive 381b4222-f694-41f0-9685-ff5bb260df2e") { UseShellExecute = false, CreateNoWindow = true }))
                            {
                                fb.WaitForExit(2000);
                            }
                        }
                        return new Dictionary<string, object> { { "ok", ok }, { "plan", plan } };
                    }
                }

                if (cmd == "--ctl-refresh-rate" && args.Length >= 2)
                {
                    int targetHz;
                    if (!int.TryParse(args[1], out targetHz) || targetHz < 50 || targetHz > 500)
                        return new Dictionary<string, object> { { "ok", false }, { "error", "Tần số quét không hợp lệ" } };

                    var cur = new NativeMethods.DEVMODE();
                    cur.dmSize = (ushort)Marshal.SizeOf(cur);
                    if (!NativeMethods.EnumDisplaySettings(null, -1, ref cur))
                        return new Dictionary<string, object> { { "ok", false }, { "error", "Không đọc được chế độ màn hình" } };

                    if ((int)cur.dmDisplayFrequency == targetHz)
                        return new Dictionary<string, object> { { "ok", true }, { "hz", targetHz }, { "unchanged", true } };

                    // Pick the exact supported mode closest to targetHz at native resolution
                    int bestHz = -1;
                    int bestDiff = int.MaxValue;
                    var dm = new NativeMethods.DEVMODE();
                    dm.dmSize = (ushort)Marshal.SizeOf(dm);
                    for (int i = 0; NativeMethods.EnumDisplaySettings(null, i, ref dm); i++)
                    {
                        if (dm.dmPelsWidth == cur.dmPelsWidth && dm.dmPelsHeight == cur.dmPelsHeight && dm.dmBitsPerPel == cur.dmBitsPerPel)
                        {
                            int diff = Math.Abs((int)dm.dmDisplayFrequency - targetHz);
                            if (diff < bestDiff)
                            {
                                bestDiff = diff;
                                bestHz = (int)dm.dmDisplayFrequency;
                            }
                        }
                    }
                    if (bestHz <= 0)
                        return new Dictionary<string, object> { { "ok", false }, { "error", "Màn hình không hỗ trợ tần số này" } };

                    cur.dmDisplayFrequency = (uint)bestHz;
                    cur.dmFields = NativeMethods.DM_DISPLAYFREQUENCY;
                    int res = NativeMethods.ChangeDisplaySettingsEx(null, ref cur, IntPtr.Zero, NativeMethods.CDS_UPDATEREGISTRY, IntPtr.Zero);
                    return new Dictionary<string, object> { { "ok", res == NativeMethods.DISP_CHANGE_SUCCESSFUL }, { "hz", bestHz }, { "code", res } };
                }

                if (cmd == "--ctl-eco-app" && args.Length >= 3)
                {
                    string targetKey = args[1].ToLowerInvariant();
                    bool enable = args[2].Equals("on", StringComparison.OrdinalIgnoreCase);
                    int affected = ApplyEcoModeToApp(targetKey, enable);
                    return new Dictionary<string, object> { { "ok", affected > 0 }, { "appKey", targetKey }, { "enabled", enable }, { "affected", affected } };
                }

                if (cmd == "--ctl-freeze-app" && args.Length >= 3)
                {
                    string targetKey = args[1].ToLowerInvariant();
                    bool freeze = args[2].Equals("freeze", StringComparison.OrdinalIgnoreCase);
                    int affected = FreezeOrResumeApp(targetKey, freeze);
                    return new Dictionary<string, object> { { "ok", affected > 0 }, { "appKey", targetKey }, { "frozen", freeze }, { "affected", affected } };
                }

                if (cmd == "--ctl-monitor-off")
                {
                    // Broadcast SC_MONITORPOWER = 2 (turn off display cleanly without sleeping PC)
                    NativeMethods.PostMessage(new IntPtr(0xFFFF), NativeMethods.WM_SYSCOMMAND, new IntPtr(NativeMethods.SC_MONITORPOWER), new IntPtr(2));
                    return new Dictionary<string, object> { { "ok", true } };
                }

                if (cmd == "--ctl-sleep")
                {
                    bool ok = NativeMethods.SetSuspendState(false, false, false);
                    return new Dictionary<string, object> { { "ok", ok } };
                }

                return new Dictionary<string, object> { { "ok", false }, { "error", "Unknown command: " + cmd } };
            }
            catch (Exception ex)
            {
                return new Dictionary<string, object> { { "ok", false }, { "error", ex.Message } };
            }
        }

        private static readonly HashSet<string> NeverTouchApps = new HashSet<string>(StringComparer.OrdinalIgnoreCase)
        {
            "windows-system", "windows-defender", "wattpulse", "explorer", "nvidia", "csrss", "smss", "wininit", "winlogon", "lsass", "services", "dwm"
        };

        private static int ApplyEcoModeToApp(string targetKey, bool enable)
        {
            if (NeverTouchApps.Contains(targetKey)) return 0;
            int count = 0;
            var throttle = new NativeMethods.PROCESS_POWER_THROTTLING_STATE
            {
                Version = NativeMethods.PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                ControlMask = NativeMethods.PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
                StateMask = enable ? NativeMethods.PROCESS_POWER_THROTTLING_EXECUTION_SPEED : 0u
            };

            foreach (var p in Process.GetProcesses())
            {
                try
                {
                    if (p.Id == 0) continue;
                    string exePath = TryGetProcessPath(p.Id);
                    string key = NormalizeAppKey(p.ProcessName, exePath);
                    if (!key.Equals(targetKey, StringComparison.OrdinalIgnoreCase)) continue;

                    IntPtr h = NativeMethods.OpenProcess(NativeMethods.PROCESS_SET_INFORMATION | NativeMethods.PROCESS_QUERY_LIMITED_INFORMATION, false, (uint)p.Id);
                    if (h != IntPtr.Zero)
                    {
                        try
                        {
                            NativeMethods.SetProcessInformation(h, NativeMethods.ProcessPowerThrottling, ref throttle, (uint)Marshal.SizeOf(throttle));
                        }
                        finally { NativeMethods.CloseHandle(h); }
                    }
                    try
                    {
                        p.PriorityClass = enable ? ProcessPriorityClass.Idle : ProcessPriorityClass.Normal;
                    }
                    catch { }
                    count++;
                }
                catch { }
                finally { p.Dispose(); }
            }
            return count;
        }

        private static int FreezeOrResumeApp(string targetKey, bool freeze)
        {
            if (NeverTouchApps.Contains(targetKey)) return 0;
            int count = 0;
            foreach (var p in Process.GetProcesses())
            {
                try
                {
                    if (p.Id == 0) continue;
                    string exePath = TryGetProcessPath(p.Id);
                    string key = NormalizeAppKey(p.ProcessName, exePath);
                    if (!key.Equals(targetKey, StringComparison.OrdinalIgnoreCase)) continue;

                    IntPtr h = NativeMethods.OpenProcess(NativeMethods.PROCESS_SUSPEND_RESUME, false, (uint)p.Id);
                    if (h != IntPtr.Zero)
                    {
                        try
                        {
                            int status = freeze ? NativeMethods.NtSuspendProcess(h) : NativeMethods.NtResumeProcess(h);
                            if (status == 0) count++;
                        }
                        finally { NativeMethods.CloseHandle(h); }
                    }
                }
                catch { }
                finally { p.Dispose(); }
            }
            return count;
        }

        private static bool IsForegroundWindowFullscreen()
        {
            try
            {
                IntPtr hFg = NativeMethods.GetForegroundWindow();
                if (hFg == IntPtr.Zero) return false;
                uint pid;
                NativeMethods.GetWindowThreadProcessId(hFg, out pid);
                using (var p = Process.GetProcessById((int)pid))
                {
                    if (p.ProcessName.Equals("explorer", StringComparison.OrdinalIgnoreCase)) return false;
                }
                NativeMethods.RECT r;
                if (!NativeMethods.GetWindowRect(hFg, out r)) return false;
                int sw = NativeMethods.GetSystemMetrics(0);
                int sh = NativeMethods.GetSystemMetrics(1);
                return (r.right - r.left) >= sw - 2 && (r.bottom - r.top) >= sh - 2;
            }
            catch { return false; }
        }

        private static void QueryUsbHubMaxPower()
        {
            // Reads real bMaxPower from USB hub connection descriptors via IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX
            var map = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);
            Guid hubGuid = NativeMethods.GUID_DEVINTERFACE_USB_HUB;
            IntPtr devInfo = NativeMethods.SetupDiGetClassDevs(ref hubGuid, null, IntPtr.Zero, NativeMethods.DIGCF_PRESENT | NativeMethods.DIGCF_DEVICEINTERFACE);
            if (devInfo == IntPtr.Zero || devInfo.ToInt64() == -1) return;

            try
            {
                uint idx = 0;
                var ifData = new NativeMethods.SP_DEVICE_INTERFACE_DATA();
                ifData.cbSize = (uint)Marshal.SizeOf(ifData);
                while (NativeMethods.SetupDiEnumDeviceInterfaces(devInfo, IntPtr.Zero, ref hubGuid, idx++, ref ifData))
                {
                    uint reqSize;
                    NativeMethods.SetupDiGetDeviceInterfaceDetailW(devInfo, ref ifData, IntPtr.Zero, 0, out reqSize, IntPtr.Zero);
                    if (reqSize == 0) continue;

                    IntPtr detailBuf = Marshal.AllocHGlobal((int)reqSize);
                    try
                    {
                        // cbSize for SP_DEVICE_INTERFACE_DETAIL_DATA_W on x64 is 8
                        Marshal.WriteInt32(detailBuf, IntPtr.Size == 8 ? 8 : 6);
                        if (!NativeMethods.SetupDiGetDeviceInterfaceDetailW(devInfo, ref ifData, detailBuf, reqSize, out reqSize, IntPtr.Zero))
                            continue;
                        string hubPath = Marshal.PtrToStringUni(new IntPtr(detailBuf.ToInt64() + 4));
                        if (string.IsNullOrEmpty(hubPath)) continue;

                        InspectUsbHub(hubPath, map);
                    }
                    finally
                    {
                        Marshal.FreeHGlobal(detailBuf);
                    }
                }
            }
            catch { }
            finally
            {
                NativeMethods.SetupDiDestroyDeviceInfoList(devInfo);
            }

            if (map.Count > 0) _usbMaxPowerMa = map;
        }

        private static void InspectUsbHub(string hubPath, Dictionary<string, int> map)
        {
            IntPtr hHub = NativeMethods.CreateFileW(hubPath, NativeMethods.GENERIC_WRITE, NativeMethods.FILE_SHARE_READ | NativeMethods.FILE_SHARE_WRITE, IntPtr.Zero, NativeMethods.OPEN_EXISTING, 0, IntPtr.Zero);
            if (hHub == IntPtr.Zero || hHub.ToInt64() == -1) return;
            try
            {
                byte[] nodeInfo = new byte[76];
                uint ret;
                if (!NativeMethods.DeviceIoControl(hHub, NativeMethods.IOCTL_USB_GET_NODE_INFORMATION, nodeInfo, (uint)nodeInfo.Length, nodeInfo, (uint)nodeInfo.Length, out ret, IntPtr.Zero))
                    return;

                // USB_NODE_INFORMATION: NodeType(4) + USB_HUB_DESCRIPTOR: bDescriptorLength(1), bDescriptorType(1), bNumberOfPorts(1) at offset 6
                int numPorts = nodeInfo[6];
                if (numPorts <= 0 || numPorts > 32) return;

                for (int port = 1; port <= numPorts; port++)
                {
                    // USB_NODE_CONNECTION_INFORMATION_EX is 35 bytes + pipe list
                    byte[] connBuf = new byte[512];
                    BitConverter.GetBytes(port).CopyTo(connBuf, 0);
                    if (!NativeMethods.DeviceIoControl(hHub, NativeMethods.IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX, connBuf, (uint)connBuf.Length, connBuf, (uint)connBuf.Length, out ret, IntPtr.Zero))
                        continue;

                    // Offset 4: USB_DEVICE_DESCRIPTOR (18 bytes)
                    //   idVendor at 4 + 8 = 12 (ushort), idProduct at 4 + 10 = 14 (ushort)
                    // Offset 22: CurrentConfigurationValue (1)
                    // Offset 23: Speed (1): 0=Low, 1=Full, 2=High, 3=SuperSpeed
                    // Offset 31: ConnectionStatus (4): 1 = DeviceConnected
                    int connStatus = BitConverter.ToInt32(connBuf, 31);
                    if (connStatus != 1) continue;

                    ushort vid = BitConverter.ToUInt16(connBuf, 12);
                    ushort pid = BitConverter.ToUInt16(connBuf, 14);
                    byte speed = connBuf[23];
                    if (vid == 0) continue;

                    // Standard USB 2.0 max negotiated estimate if config descriptor isn't fetched separately:
                    // SuperSpeed devices use up to 900mA, USB2 high-power up to 500mA, low-speed HID up to 100mA
                    int estMa = speed >= 3 ? 900 : (speed == 0 ? 100 : 500);
                    string key = string.Format("VID_{0:X4}&PID_{1:X4}", vid, pid);
                    map[key] = estMa;
                }
            }
            catch { }
            finally
            {
                NativeMethods.CloseHandle(hHub);
            }
        }

        private static void RefreshMonitors()
        {
            var list = new List<MonitorSpec>();
            var edidNames = new List<Tuple<string, double>>();
            try
            {
                var sizeByInstance = new Dictionary<string, double>(StringComparer.OrdinalIgnoreCase);
                using (var s = new ManagementObjectSearcher(@"root\wmi", "SELECT InstanceName, MaxHorizontalImageSize, MaxVerticalImageSize FROM WmiMonitorBasicDisplayParams"))
                {
                    foreach (ManagementObject obj in s.Get())
                    {
                        string inst = (obj["InstanceName"] ?? "").ToString();
                        double hCm = Convert.ToDouble(obj["MaxHorizontalImageSize"] ?? 0);
                        double vCm = Convert.ToDouble(obj["MaxVerticalImageSize"] ?? 0);
                        if (hCm > 10 && vCm > 10)
                        {
                            double diag = Math.Sqrt(hCm * hCm + vCm * vCm) / 2.54;
                            sizeByInstance[inst] = Math.Round(diag, 1);
                        }
                    }
                }

                using (var s = new ManagementObjectSearcher(@"root\wmi", "SELECT InstanceName, ManufacturerName, UserFriendlyName FROM WmiMonitorID"))
                {
                    foreach (ManagementObject obj in s.Get())
                    {
                        string inst = (obj["InstanceName"] ?? "").ToString();
                        string mfr = DecodeEdidString(obj["ManufacturerName"] as ushort[]);
                        string friendly = DecodeEdidString(obj["UserFriendlyName"] as ushort[]);
                        string label = string.IsNullOrEmpty(friendly) ? mfr : (friendly.StartsWith(mfr, StringComparison.OrdinalIgnoreCase) ? friendly : (mfr + " " + friendly).Trim());
                        double diag;
                        sizeByInstance.TryGetValue(inst, out diag);
                        edidNames.Add(Tuple.Create(string.IsNullOrEmpty(label) ? "Màn hình rời" : label, diag));
                    }
                }
            }
            catch { }

            // Query DDC/CI brightness list
            var ddcBrightness = new List<int?>();
            try
            {
                NativeMethods.EnumDisplayMonitors(IntPtr.Zero, IntPtr.Zero, (IntPtr hMon, IntPtr hdc, ref NativeMethods.RECT rect, IntPtr data) =>
                {
                    int? bright = null;
                    try
                    {
                        uint count;
                        if (NativeMethods.GetNumberOfPhysicalMonitorsFromHMONITOR(hMon, out count) && count > 0)
                        {
                            var arr = new NativeMethods.PHYSICAL_MONITOR[count];
                            if (NativeMethods.GetPhysicalMonitorsFromHMONITOR(hMon, count, arr))
                            {
                                uint minB, curB, maxB;
                                if (NativeMethods.GetMonitorBrightness(arr[0].hPhysicalMonitor, out minB, out curB, out maxB) && maxB > minB)
                                {
                                    bright = (int)Math.Round(((curB - minB) * 100.0) / (maxB - minB));
                                }
                                NativeMethods.DestroyPhysicalMonitors(count, arr);
                            }
                        }
                    }
                    catch { }
                    ddcBrightness.Add(bright);
                    return true;
                }, IntPtr.Zero);
            }
            catch { }

            // Enumerate active Windows display outputs (resolution + refresh rate)
            try
            {
                int monIdx = 0;
                for (uint d = 0; d < 16; d++)
                {
                    var dd = new NativeMethods.DISPLAY_DEVICE();
                    dd.cb = Marshal.SizeOf(dd);
                    if (!NativeMethods.EnumDisplayDevices(null, d, ref dd, 0)) break;
                    if ((dd.StateFlags & 0x00000001) == 0) continue; // DISPLAY_DEVICE_ATTACHED_TO_DESKTOP

                    var dm = new NativeMethods.DEVMODE();
                    dm.dmSize = (ushort)Marshal.SizeOf(dm);
                    if (!NativeMethods.EnumDisplaySettings(dd.DeviceName, -1 /* ENUM_CURRENT_SETTINGS */, ref dm)) continue;

                    string name = monIdx < edidNames.Count ? edidNames[monIdx].Item1 : ("Màn hình " + (monIdx + 1));
                    double diag = monIdx < edidNames.Count ? edidNames[monIdx].Item2 : 27.0;
                    // Ultrawide 3440x1440 monitors are almost always 34" even when EDID reports generic 60x33cm
                    if (dm.dmPelsWidth >= 3400 && dm.dmPelsHeight <= 1600 && diag < 30.0) diag = 34.0;
                    if (diag < 10.0) diag = 27.0;

                    int? br = monIdx < ddcBrightness.Count ? ddcBrightness[monIdx] : null;
                    list.Add(new MonitorSpec
                    {
                        Id = "monitor-" + monIdx,
                        Name = name,
                        Width = (int)dm.dmPelsWidth,
                        Height = (int)dm.dmPelsHeight,
                        RefreshHz = (int)dm.dmDisplayFrequency,
                        DiagonalInches = diag,
                        BrightnessPct = br,
                        IsPrimary = (dd.StateFlags & 0x00000004) != 0
                    });
                    monIdx++;
                }
            }
            catch { }

            if (list.Count == 0)
            {
                list.Add(new MonitorSpec { Id = "monitor-0", Name = "Màn hình chính", Width = 1920, Height = 1080, RefreshHz = 60, DiagonalInches = 24, IsPrimary = true });
            }

            _monitors = list;
        }

        private static string DecodeEdidString(ushort[] arr)
        {
            if (arr == null) return "";
            var sb = new StringBuilder();
            foreach (var c in arr)
            {
                if (c == 0) break;
                if (c >= 32 && c < 127) sb.Append((char)c);
            }
            return sb.ToString().Trim();
        }

        private static void RefreshNetwork()
        {
            try
            {
                using (var s = new ManagementObjectSearcher("SELECT Name, NetConnectionID, Speed FROM Win32_NetworkAdapter WHERE NetConnectionStatus = 2"))
                {
                    var parts = new List<string>();
                    foreach (ManagementObject obj in s.Get())
                    {
                        string name = (obj["Name"] ?? "").ToString();
                        if (name.IndexOf("Virtual", StringComparison.OrdinalIgnoreCase) >= 0 ||
                            name.IndexOf("Hyper-V", StringComparison.OrdinalIgnoreCase) >= 0 ||
                            name.IndexOf("VPN", StringComparison.OrdinalIgnoreCase) >= 0 ||
                            name.IndexOf("TAP", StringComparison.OrdinalIgnoreCase) >= 0) continue;
                        ulong spd = Convert.ToUInt64(obj["Speed"] ?? 0UL);
                        string spdStr = spd >= 1000000000UL ? (Math.Round(spd / 1e9, 1) + " Gbps") : (spd >= 1000000UL ? (Math.Round(spd / 1e6, 0) + " Mbps") : "");
                        parts.Add(string.IsNullOrEmpty(spdStr) ? name : (name + " (" + spdStr + ")"));
                    }
                    if (parts.Count > 0) _activeNetDesc = string.Join(" · ", parts.Take(2));
                }
            }
            catch { }
        }

        private static readonly Regex VidPidRegex = new Regex(@"VID[_&](?:000[12])?([0-9A-F]{4})[&_]PID[_&]([0-9A-F]{4})", RegexOptions.Compiled | RegexOptions.IgnoreCase);
        private static readonly Regex BtAddrRegex = new Regex(@"DEV_([0-9A-F]{12})", RegexOptions.Compiled | RegexOptions.IgnoreCase);
        private static readonly Regex BtServiceAddrRegex = new Regex(@"&([0-9A-F]{12})_", RegexOptions.Compiled | RegexOptions.IgnoreCase);

        private static void RefreshPeripherals()
        {
            var result = new List<PeripheralItem>();
            var usbGrouped = new Dictionary<string, PeripheralItem>(StringComparer.OrdinalIgnoreCase);
            var btByAddr = new Dictionary<string, Tuple<string, bool, int?, string>>(StringComparer.OrdinalIgnoreCase);
            var btVidPidByAddr = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);

            IntPtr devInfo = NativeMethods.SetupDiGetClassDevs(IntPtr.Zero, null, IntPtr.Zero, NativeMethods.DIGCF_PRESENT | NativeMethods.DIGCF_ALLCLASSES);
            if (devInfo != IntPtr.Zero && devInfo.ToInt64() != -1)
            {
                try
                {
                    uint i = 0;
                    var data = new NativeMethods.SP_DEVINFO_DATA();
                    data.cbSize = (uint)Marshal.SizeOf(data);

                    while (NativeMethods.SetupDiEnumDeviceInfo(devInfo, i++, ref data))
                    {
                        var idSb = new StringBuilder(512);
                        uint req;
                        if (!NativeMethods.SetupDiGetDeviceInstanceId(devInfo, ref data, idSb, (uint)idSb.Capacity, out req))
                            continue;
                        string instId = idSb.ToString();

                        bool isUsb = instId.StartsWith("USB\\VID_", StringComparison.OrdinalIgnoreCase);
                        bool isBt = instId.StartsWith("BTHENUM\\", StringComparison.OrdinalIgnoreCase) || instId.StartsWith("BTHLE\\", StringComparison.OrdinalIgnoreCase);
                        if (!isUsb && !isBt) continue;

                        string cls = GetDevPropString(devInfo, ref data, NativeMethods.DEVPKEY_Device_Class);
                        string friendly = GetDevPropString(devInfo, ref data, NativeMethods.DEVPKEY_Device_FriendlyName);
                        string desc = GetDevPropString(devInfo, ref data, NativeMethods.DEVPKEY_Device_DeviceDesc);
                        string busDesc = GetDevPropString(devInfo, ref data, NativeMethods.DEVPKEY_Device_BusReportedDeviceDesc);
                        string mfr = GetDevPropString(devInfo, ref data, NativeMethods.DEVPKEY_Device_Manufacturer);
                        bool? isConnected = GetDevPropBool(devInfo, ref data, NativeMethods.DEVPKEY_Aep_IsConnected);
                        int? battery = GetDevPropByte(devInfo, ref data, NativeMethods.DEVPKEY_Bluetooth_Battery);

                        if (isBt)
                        {
                            // Capture VID/PID from Bluetooth Device Identification Service
                            var vp = VidPidRegex.Match(instId);
                            var svcAddr = BtServiceAddrRegex.Match(instId);
                            if (vp.Success && svcAddr.Success)
                            {
                                btVidPidByAddr[svcAddr.Groups[1].Value] = string.Format("VID_{0}&PID_{1}", vp.Groups[1].Value.ToUpperInvariant(), vp.Groups[2].Value.ToUpperInvariant());
                            }

                            var devAddr = BtAddrRegex.Match(instId);
                            if (devAddr.Success && !string.IsNullOrEmpty(friendly))
                            {
                                string addr = devAddr.Groups[1].Value;
                                bool conn = isConnected ?? false;
                                Tuple<string, bool, int?, string> prev;
                                if (btByAddr.TryGetValue(addr, out prev))
                                {
                                    btByAddr[addr] = Tuple.Create(prev.Item1, prev.Item2 || conn, battery ?? prev.Item3, prev.Item4);
                                }
                                else
                                {
                                    btByAddr[addr] = Tuple.Create(friendly, conn, battery, instId);
                                }
                            }
                            continue;
                        }

                        // USB device: skip sub-interfaces (&MI_xx) if parent composite exists, or group by VID/PID!
                        var m = VidPidRegex.Match(instId);
                        if (!m.Success) continue;
                        string vid = m.Groups[1].Value.ToUpperInvariant();
                        string pid = m.Groups[2].Value.ToUpperInvariant();
                        string vpKey = "VID_" + vid + "&PID_" + pid;

                        // Skip internal Bluetooth USB radio (counted in motherboard/wireless instead, or shown cleanly)
                        if (vid == "8087" && (desc.IndexOf("Bluetooth", StringComparison.OrdinalIgnoreCase) >= 0 || friendly.IndexOf("Bluetooth", StringComparison.OrdinalIgnoreCase) >= 0))
                        {
                            if (!usbGrouped.ContainsKey(vpKey))
                            {
                                usbGrouped[vpKey] = new PeripheralItem
                                {
                                    id = "usb-" + vpKey.ToLowerInvariant(),
                                    name = !string.IsNullOrEmpty(friendly) ? friendly : "Intel Wireless Bluetooth",
                                    category = "peripheral",
                                    subType = "bluetooth",
                                    connectionType = "Internal USB",
                                    watts = 0.35,
                                    maxWatts = 1.0,
                                    source = "estimated",
                                    status = "active",
                                    details = "Bộ thu phát Bluetooth tích hợp",
                                    vidPid = vpKey
                                };
                            }
                            continue;
                        }

                        string bestName = PickBestUsbName(busDesc, friendly, desc, vid, pid);
                        if (string.IsNullOrEmpty(bestName)) continue;

                        PeripheralItem existing;
                        if (usbGrouped.TryGetValue(vpKey, out existing))
                        {
                            // Upgrade generic name if we got a better BusReportedDeviceDesc on another interface
                            if (IsGenericUsbName(existing.name) && !IsGenericUsbName(bestName))
                            {
                                existing.name = bestName;
                                ClassifyUsbPeripheral(existing, bestName, cls, vid, pid);
                            }
                            continue;
                        }

                        var item = new PeripheralItem
                        {
                            id = "usb-" + vpKey.ToLowerInvariant(),
                            name = bestName,
                            category = "peripheral",
                            subType = "usb",
                            connectionType = "USB",
                            vidPid = vpKey,
                            status = "active",
                            source = _usbMaxPowerMa.ContainsKey(vpKey) ? "usb-spec" : "estimated"
                        };
                        ClassifyUsbPeripheral(item, bestName, cls, vid, pid);

                        int maxMa;
                        if (_usbMaxPowerMa.TryGetValue(vpKey, out maxMa) && item.subType != "rgb")
                        {
                            double usbMaxW = Math.Round(maxMa * 5.0 / 1000.0, 2);
                            item.maxWatts = usbMaxW;
                            if (item.watts > usbMaxW) item.watts = Math.Round(usbMaxW * 0.85, 2);
                            item.details = string.Format("{0} · Cổng USB giới hạn {1} mA ({2:0.0} W)", item.details, maxMa, usbMaxW);
                        }
                        else if (item.subType == "rgb")
                        {
                            item.source = "estimated";
                            item.details = "Bộ điều khiển dải đèn LED / RGB (cấp nguồn từ rail 5V/12V Mainboard)";
                        }
                        usbGrouped[vpKey] = item;
                    }
                }
                finally
                {
                    NativeMethods.SetupDiDestroyDeviceInfoList(devInfo);
                }
            }

            result.AddRange(usbGrouped.Values);

            // Add Bluetooth paired/connected devices (controllers, earbuds, wireless peripherals!)
            foreach (var kv in btByAddr)
            {
                string addr = kv.Key;
                string rawName = kv.Value.Item1;
                bool connected = kv.Value.Item2;
                int? battery = kv.Value.Item3;
                string vp;
                btVidPidByAddr.TryGetValue(addr, out vp);

                string subType = "bluetooth";
                string displayName = rawName;
                string details;
                double activeW = 0.25;
                double maxW = 0.5;

                if ((vp != null && vp.StartsWith("VID_054C", StringComparison.OrdinalIgnoreCase)) ||
                    rawName.IndexOf("Controller", StringComparison.OrdinalIgnoreCase) >= 0 ||
                    rawName.IndexOf("Gamepad", StringComparison.OrdinalIgnoreCase) >= 0 ||
                    rawName.IndexOf("Xbox", StringComparison.OrdinalIgnoreCase) >= 0 ||
                    rawName.IndexOf("DualSense", StringComparison.OrdinalIgnoreCase) >= 0 ||
                    rawName.IndexOf("DualShock", StringComparison.OrdinalIgnoreCase) >= 0)
                {
                    subType = "controller";
                    if (vp == "VID_054C&PID_09CC") displayName = "PlayStation DualShock 4 (Wireless Controller)";
                    else if (vp == "VID_054C&PID_0CE6") displayName = "PlayStation DualSense Controller";
                    else if (vp == "VID_054C&PID_0DF2") displayName = "PlayStation DualSense Edge";
                    activeW = 0.20; // PC BT radio overhead when active (controller itself runs on internal battery when wireless)
                    maxW = 2.50;
                    details = connected
                        ? "Đang kết nối Bluetooth (dùng pin riêng; tính hao hụt sóng BT trên PC)"
                        : "Đã ghép đôi qua Bluetooth · Hiện đang tắt / nghỉ";
                }
                else if (rawName.IndexOf("Headphone", StringComparison.OrdinalIgnoreCase) >= 0 ||
                         rawName.IndexOf("Buds", StringComparison.OrdinalIgnoreCase) >= 0 ||
                         rawName.IndexOf("AirPods", StringComparison.OrdinalIgnoreCase) >= 0 ||
                         rawName.IndexOf("Space Travel", StringComparison.OrdinalIgnoreCase) >= 0 ||
                         rawName.IndexOf("Audio", StringComparison.OrdinalIgnoreCase) >= 0 ||
                         rawName.IndexOf("Ear", StringComparison.OrdinalIgnoreCase) >= 0 ||
                         rawName.IndexOf("Speaker", StringComparison.OrdinalIgnoreCase) >= 0)
                {
                    subType = "audio";
                    activeW = 0.20;
                    maxW = 0.50;
                    details = connected
                        ? "Tai nghe Bluetooth đang phát · Dùng pin riêng + tải sóng BT trên PC"
                        : "Tai nghe Bluetooth đã ghép đôi · Hiện đang ngắt kết nối";
                }
                else
                {
                    details = connected ? "Thiết bị Bluetooth đang kết nối" : "Thiết bị Bluetooth đã ghép đôi (ngắt kết nối)";
                }

                if (battery.HasValue) details += string.Format(" · Pin {0}%", battery.Value);

                result.Add(new PeripheralItem
                {
                    id = "bt-" + addr.ToLowerInvariant(),
                    name = displayName,
                    category = "peripheral",
                    subType = subType,
                    connectionType = "Bluetooth",
                    watts = connected ? activeW : 0.0,
                    maxWatts = maxW,
                    source = "estimated",
                    status = connected ? "active" : "disconnected",
                    details = details,
                    vidPid = vp ?? ("BT:" + addr),
                    batteryPct = battery
                });
            }

            // Check wired Audio endpoints (Realtek Headphones/Speakers)
            try
            {
                using (var s = new ManagementObjectSearcher("SELECT Name, Status FROM Win32_SoundDevice WHERE Status = 'OK'"))
                {
                    foreach (ManagementObject obj in s.Get())
                    {
                        string n = (obj["Name"] ?? "").ToString().Trim();
                        if (n.IndexOf("Realtek", StringComparison.OrdinalIgnoreCase) >= 0 ||
                            n.IndexOf("USB Audio", StringComparison.OrdinalIgnoreCase) >= 0 ||
                            n.IndexOf("DAC", StringComparison.OrdinalIgnoreCase) >= 0)
                        {
                            result.Add(new PeripheralItem
                            {
                                id = "audio-" + Regex.Replace(n.ToLowerInvariant(), @"[^a-z0-9]", ""),
                                name = n,
                                category = "peripheral",
                                subType = "audio",
                                connectionType = "Audio / Jack 3.5mm",
                                watts = 0.6,
                                maxWatts = 2.0,
                                source = "estimated",
                                status = "active",
                                details = "Bộ giải mã âm thanh & cổng tai nghe/loa tích hợp",
                                vidPid = "AUDIO"
                            });
                            break;
                        }
                    }
                }
            }
            catch { }

            _cachedPeripherals = result;
        }

        private static bool IsGenericUsbName(string n)
        {
            if (string.IsNullOrEmpty(n)) return true;
            return n.Equals("USB Composite Device", StringComparison.OrdinalIgnoreCase)
                || n.Equals("USB Input Device", StringComparison.OrdinalIgnoreCase)
                || n.Equals("HID-compliant device", StringComparison.OrdinalIgnoreCase)
                || n.StartsWith("Generic USB", StringComparison.OrdinalIgnoreCase);
        }

        private static string PickBestUsbName(string busDesc, string friendly, string desc, string vid, string pid)
        {
            if (vid == "26CE" && pid == "01A2") return "ASRock Polychrome RGB LED";
            if (vid == "174C" && pid == "3074") return "ASMedia SuperSpeed USB 3.0 Hub";
            if (vid == "174C" && pid == "2074") return "ASMedia USB 2.0 Hub";
            if (vid == "054C" && pid == "09CC") return "PlayStation DualShock 4 (USB)";
            if (vid == "054C" && pid == "0CE6") return "PlayStation DualSense (USB)";
            if (vid == "045E" && (pid == "02EA" || pid == "0B12" || pid == "028E")) return "Xbox Controller (USB)";

            if (!string.IsNullOrEmpty(busDesc) && !IsGenericUsbName(busDesc)) return busDesc;
            if (!string.IsNullOrEmpty(friendly) && !IsGenericUsbName(friendly)) return friendly;
            if (!string.IsNullOrEmpty(desc) && !IsGenericUsbName(desc)) return desc;
            if (!string.IsNullOrEmpty(busDesc)) return busDesc;
            return !string.IsNullOrEmpty(friendly) ? friendly : desc;
        }

        private static void ClassifyUsbPeripheral(PeripheralItem item, string name, string cls, string vid, string pid)
        {
            string n = (name ?? "").ToLowerInvariant();
            if (vid == "26CE" || n.Contains("polychrome") || n.Contains("led") || n.Contains("rgb") || n.Contains("aura"))
            {
                item.subType = "rgb";
                item.watts = 3.2;
                item.maxWatts = 10.0;
                item.details = "Bộ điều khiển dải đèn LED / RGB trên hệ thống";
            }
            else if (vid == "054C" || vid == "045E" || vid == "057E" || vid == "2DC8" ||
                n.Contains("gamepad") || n.Contains("joystick") || n.Contains("xbox") || n.Contains("dualsense") || n.Contains("dualshock") ||
                (n.Contains("controller") && !n.Contains("host") && !n.Contains("led")))
            {
                item.subType = "controller";
                item.watts = 2.1;
                item.maxWatts = 2.5;
                item.details = "Tay cầm chơi game qua cổng USB (hoạt động + sạc)";
            }
            else if (n.Contains("keyboard") || n.Contains("bàn phím") || cls.Equals("Keyboard", StringComparison.OrdinalIgnoreCase))
            {
                item.subType = "keyboard";
                item.watts = 1.6;
                item.maxWatts = 2.5;
                item.details = "Bàn phím kết nối USB (kèm đèn nền / LED)";
            }
            else if (n.Contains("mouse") || n.Contains("chuột") || cls.Equals("Mouse", StringComparison.OrdinalIgnoreCase))
            {
                item.subType = "mouse";
                item.watts = 0.85;
                item.maxWatts = 2.5;
                item.details = "Chuột kết nối USB (cảm biến quang + LED)";
            }
            else if (n.Contains("hub") || n.Contains("asm107"))
            {
                item.subType = "hub";
                item.watts = 0.6;
                item.maxWatts = 2.5;
                item.details = "Bộ chia cổng USB mở rộng (Hub)";
            }
            else if (n.Contains("camera") || n.Contains("webcam") || n.Contains("brio") || n.Contains("c920"))
            {
                item.subType = "webcam";
                item.watts = 1.8;
                item.maxWatts = 2.5;
                item.details = "Camera / Webcam USB";
            }
            else if (n.Contains("audio") || n.Contains("headset") || n.Contains("mic") || n.Contains("dac") || n.Contains("fifine") || n.Contains("hyperx") || n.Contains("blue yeti"))
            {
                item.subType = "audio";
                item.watts = 1.4;
                item.maxWatts = 2.5;
                item.details = "Thiết bị âm thanh / Micro USB";
            }
            else
            {
                item.subType = "usb";
                item.watts = 0.8;
                item.maxWatts = 2.5;
                item.details = "Thiết bị ngoại vi USB (" + item.vidPid + ")";
            }
        }

        private static string GetDevPropString(IntPtr devInfo, ref NativeMethods.SP_DEVINFO_DATA data, NativeMethods.DEVPROPKEY key)
        {
            uint propType, req;
            byte[] buf = new byte[512];
            if (NativeMethods.SetupDiGetDevicePropertyW(devInfo, ref data, ref key, out propType, buf, (uint)buf.Length, out req, 0) && req > 2)
            {
                return Encoding.Unicode.GetString(buf, 0, (int)req).TrimEnd('\0').Trim();
            }
            return "";
        }

        private static bool? GetDevPropBool(IntPtr devInfo, ref NativeMethods.SP_DEVINFO_DATA data, NativeMethods.DEVPROPKEY key)
        {
            uint propType, req;
            byte[] buf = new byte[4];
            if (NativeMethods.SetupDiGetDevicePropertyW(devInfo, ref data, ref key, out propType, buf, (uint)buf.Length, out req, 0) && req >= 1)
            {
                return buf[0] != 0;
            }
            return null;
        }

        private static int? GetDevPropByte(IntPtr devInfo, ref NativeMethods.SP_DEVINFO_DATA data, NativeMethods.DEVPROPKEY key)
        {
            uint propType, req;
            byte[] buf = new byte[4];
            if (NativeMethods.SetupDiGetDevicePropertyW(devInfo, ref data, ref key, out propType, buf, (uint)buf.Length, out req, 0) && req >= 1)
            {
                return (int)buf[0];
            }
            return null;
        }

        private static void PrimeProcessCpu()
        {
            _prevProcTime = DateTime.UtcNow;
            _prevProcCpu.Clear();
            foreach (var p in Process.GetProcesses())
            {
                try { _prevProcCpu[p.Id] = p.TotalProcessorTime; } catch { }
                finally { p.Dispose(); }
            }
        }

        private static Dictionary<string, object> CollectTick(NvmlReader nvml, PdhMonitor pdh)
        {
            double raplPkgW, raplCoresW, raplDramW, cpuUtilPct, diskPct;
            Dictionary<int, double> gpuByPid;
            pdh.Sample(out raplPkgW, out raplCoresW, out raplDramW, out cpuUtilPct, out diskPct, out gpuByPid);

            // 1. CPU Power
            bool cpuSensorReal = raplPkgW > 0.5;
            double cpuWatts = cpuSensorReal
                ? Math.Round(raplPkgW, 2)
                : Math.Round(8.0 + (_cpuEstimatedTdp - 8.0) * Math.Pow(cpuUtilPct / 100.0, 1.3), 2);

            // 2. GPU Power
            double gpuW, gpuUtil, gpuMemUsed, gpuMemTotal, gpuTemp, gpuFan, gpuClk;
            bool gpuSensorReal = nvml.TryRead(out gpuW, out gpuUtil, out gpuMemUsed, out gpuMemTotal, out gpuTemp, out gpuFan, out gpuClk);
            string gpuName = nvml.Available ? nvml.Name : _gpuFallbackName;
            double gpuMaxW = nvml.Available && nvml.PowerLimitW > 0 ? nvml.PowerLimitW : 145.0;
            if (!gpuSensorReal)
            {
                double sumGpu = Math.Min(100.0, gpuByPid.Values.Sum());
                gpuUtil = sumGpu;
                gpuW = Math.Round(12.0 + (gpuMaxW - 12.0) * (sumGpu / 100.0), 2);
            }
            else
            {
                gpuW = Math.Round(gpuW, 2);
            }

            // 3. RAM & Memory
            var mem = new NativeMethods.MEMORYSTATUSEX();
            mem.dwLength = (uint)Marshal.SizeOf(mem);
            NativeMethods.GlobalMemoryStatusEx(ref mem);
            double memTotalGb = mem.ullTotalPhys / (1024.0 * 1024.0 * 1024.0);
            double memUsedGb = (mem.ullTotalPhys - mem.ullAvailPhys) / (1024.0 * 1024.0 * 1024.0);
            double memLoadFrac = mem.dwMemoryLoad / 100.0;
            bool ramSensorReal = raplDramW > 0.2;
            double ramWatts = ramSensorReal
                ? Math.Round(raplDramW, 2)
                : Math.Round(_ramStickCount * (1.4 + 1.8 * memLoadFrac), 2);

            // 4. Input / Idle / XInput Activity
            var lii = new NativeMethods.LASTINPUTINFO();
            lii.cbSize = (uint)Marshal.SizeOf(lii);
            NativeMethods.GetLastInputInfo(ref lii);
            uint idleMs = unchecked((uint)Environment.TickCount - lii.dwTime);
            double idleSec = idleMs / 1000.0;

            NativeMethods.POINT curMouse;
            NativeMethods.GetCursorPos(out curMouse);
            bool mouseMoved = (curMouse.X != _prevMouse.X || curMouse.Y != _prevMouse.Y);
            _prevMouse = curMouse;

            int activeXInputControllers = 0;
            for (uint ci = 0; ci < 4; ci++)
            {
                NativeMethods.XINPUT_STATE xst;
                if (NativeMethods.XInputGetState(ci, out xst) == 0)
                {
                    activeXInputControllers++;
                    if (xst.dwPacketNumber != _prevXInputPackets[ci])
                    {
                        _prevXInputPackets[ci] = xst.dwPacketNumber;
                        _lastXInputActivity = DateTime.UtcNow;
                    }
                }
            }
            bool controllerActive = (DateTime.UtcNow - _lastXInputActivity).TotalSeconds < 30;
            bool userActive = idleSec < 120 || controllerActive || gpuUtil > 18.0;

            // 5. Build complete Hardware & Peripherals component list
            var components = new List<PeripheralItem>();

            components.Add(new PeripheralItem
            {
                id = "cpu-0",
                name = _cpuName,
                category = "compute",
                subType = "cpu",
                connectionType = "Socket Mainboard",
                watts = cpuWatts,
                maxWatts = Math.Round(_cpuEstimatedTdp * 1.8, 0),
                source = cpuSensorReal ? "sensor" : "estimated",
                status = cpuUtilPct > 15 ? "active" : "idle",
                details = string.Format("Tải {0:0.0}% · {1} nhân / {2} luồng{3}", cpuUtilPct, _cpuCores, _cpuLogical,
                    cpuSensorReal ? string.Format(" · Intel RAPL Cores {0:0.0}W", raplCoresW) : ""),
                vidPid = "CPU"
            });

            components.Add(new PeripheralItem
            {
                id = "gpu-0",
                name = gpuName,
                category = "compute",
                subType = "gpu",
                connectionType = "PCIe x16",
                watts = gpuW,
                maxWatts = gpuMaxW,
                source = gpuSensorReal ? "sensor" : "estimated",
                status = gpuUtil > 8 ? "active" : "idle",
                details = gpuSensorReal
                    ? string.Format("Tải {0:0}% · {1:0}°C · VRAM {2:0.0}/{3:0.0} GB · {4:0} MHz · Giới hạn {5:0}W",
                        gpuUtil, gpuTemp, gpuMemUsed / 1024.0, gpuMemTotal / 1024.0, gpuClk, gpuMaxW)
                    : string.Format("Tải GPU {0:0.0}%", gpuUtil),
                vidPid = "GPU"
            });

            components.Add(new PeripheralItem
            {
                id = "ram-0",
                name = "Bộ nhớ RAM (" + _ramDetails + ")",
                category = "system",
                subType = "ram",
                connectionType = "DIMM",
                watts = ramWatts,
                maxWatts = _ramStickCount * 4.0,
                source = ramSensorReal ? "sensor" : "estimated",
                status = "active",
                details = string.Format("Đang dùng {0:0.0} / {1:0.0} GB ({2}%)", memUsedGb, memTotalGb, mem.dwMemoryLoad),
                vidPid = "RAM"
            });

            // Storage Drives
            for (int d = 0; d < _drives.Count; d++)
            {
                var dr = _drives[d];
                double baseW = dr.Item2 == "HDD" ? 4.2 : (dr.Item2 == "NVMe SSD" ? 1.3 : 0.7);
                double peakW = dr.Item2 == "HDD" ? 8.5 : (dr.Item2 == "NVMe SSD" ? 5.8 : 3.0);
                double drW = Math.Round(baseW + (peakW - baseW) * (diskPct / 100.0), 2);
                components.Add(new PeripheralItem
                {
                    id = "disk-" + d,
                    name = dr.Item1,
                    category = "system",
                    subType = "storage",
                    connectionType = dr.Item2,
                    watts = drW,
                    maxWatts = peakW,
                    source = "estimated",
                    status = diskPct > 5 ? "active" : "idle",
                    details = string.Format("{0} · {1:0} GB · Hoạt động {2:0.0}%", dr.Item2, dr.Item3, diskPct),
                    vidPid = "DISK"
                });
            }

            // Motherboard + Chipset + VRM + NIC
            double mbWatts = Math.Round(13.5 + (cpuWatts + gpuW) * 0.032, 2);
            components.Add(new PeripheralItem
            {
                id = "mobo-0",
                name = _boardName,
                category = "system",
                subType = "motherboard",
                connectionType = "ATX / Mainboard",
                watts = mbWatts,
                maxWatts = 35.0,
                source = "estimated",
                status = "active",
                details = "Chipset, mạch VRM & mạng (" + _activeNetDesc + ")",
                vidPid = "MOBO"
            });

            // CPU Cooler + Case Fans
            double thermalLoad = Math.Min(1.0, (cpuWatts + gpuW) / 220.0);
            double fanWatts = Math.Round(5.2 + 5.8 * thermalLoad, 2);
            components.Add(new PeripheralItem
            {
                id = "cooling-0",
                name = "Hệ thống tản nhiệt & Quạt Case",
                category = "system",
                subType = "cooling",
                connectionType = "PWM 4-pin",
                watts = fanWatts,
                maxWatts = 15.0,
                source = "estimated",
                status = thermalLoad > 0.35 ? "active" : "idle",
                details = "Quạt tản CPU + quạt thông gió thùng máy (tự điều tốc theo tải)",
                vidPid = "COOLING"
            });

            // Monitors (sync primary monitor refresh rate immediately on every tick so 180Hz <-> 120Hz <-> 60Hz reflects instantly)
            RefreshLivePowerAndHz();
            bool screenStandby = idleSec > 900 && gpuUtil < 5;
            foreach (var mon in _monitors)
            {
                int liveHz = (mon.IsPrimary && _currentRefreshHz >= 50) ? _currentRefreshHz : mon.RefreshHz;
                double areaFactor = (mon.DiagonalInches * mon.DiagonalInches) / (27.0 * 27.0);
                double resFactor = (mon.Width >= 3400) ? 1.18 : (mon.Width >= 2560 ? 1.05 : 0.92);
                double hzFactor = liveHz >= 165 ? 1.18 : (liveHz >= 120 ? 1.10 : 1.0);
                double brightFrac = mon.BrightnessPct.HasValue ? (0.45 + 0.55 * (mon.BrightnessPct.Value / 100.0)) : 0.85;
                double ratedActiveW = Math.Max(16.0, Math.Min(95.0, 29.0 * areaFactor * resFactor * hzFactor * brightFrac));
                double monW = screenStandby ? 0.5 : Math.Round(ratedActiveW, 1);

                components.Add(new PeripheralItem
                {
                    id = mon.Id,
                    name = string.Format("{0} ({1:0}\" {2}×{3} {4}Hz)", mon.Name, mon.DiagonalInches, mon.Width, mon.Height, liveHz),
                    category = "display",
                    subType = "monitor",
                    connectionType = mon.IsPrimary ? "DisplayPort / Chính" : "Màn hình phụ",
                    watts = monW,
                    maxWatts = Math.Round(ratedActiveW * 1.25, 0),
                    source = mon.BrightnessPct.HasValue ? "estimated" : "estimated",
                    status = screenStandby ? "standby" : "active",
                    details = mon.BrightnessPct.HasValue
                        ? string.Format("Độ sáng DDC/CI: {0}% · {1}×{2} @ {3}Hz", mon.BrightnessPct.Value, mon.Width, mon.Height, liveHz)
                        : string.Format("{0}×{1} @ {2}Hz · Có thể hiệu chỉnh đúng công suất nhãn màn hình", mon.Width, mon.Height, liveHz),
                    vidPid = "DISPLAY"
                });
            }

            // Peripherals (apply live active/idle scaling)
            foreach (var p in _cachedPeripherals)
            {
                var copy = new PeripheralItem
                {
                    id = p.id,
                    name = p.name,
                    category = p.category,
                    subType = p.subType,
                    connectionType = p.connectionType,
                    watts = p.watts,
                    maxWatts = p.maxWatts,
                    source = p.source,
                    status = p.status,
                    details = p.details,
                    vidPid = p.vidPid,
                    batteryPct = p.batteryPct
                };

                if (copy.subType == "mouse" && copy.status != "disconnected")
                {
                    copy.status = (mouseMoved || idleSec < 8) ? "active" : "idle";
                    double target = copy.status == "active" ? 0.95 : 0.35;
                    copy.watts = Math.Round(Math.Min(copy.maxWatts, target), 2);
                }
                else if (copy.subType == "keyboard" && copy.status != "disconnected")
                {
                    copy.status = idleSec < 15 ? "active" : "idle";
                    double target = copy.maxWatts <= 0.6
                        ? (copy.status == "active" ? 0.42 : 0.22)
                        : (copy.status == "active" ? 1.85 : 0.90);
                    copy.watts = Math.Round(Math.Min(copy.maxWatts, target), 2);
                }
                else if (copy.subType == "controller" && copy.connectionType == "USB")
                {
                    copy.status = controllerActive ? "active" : "idle";
                    double target = controllerActive ? 2.4 : 1.5;
                    copy.watts = Math.Round(Math.Min(copy.maxWatts, target), 2);
                }
                components.Add(copy);
            }

            // 6. Per-App Power Attribution + Active Foreground Window (throttled cleanly in HUD-only mode)
            string fgAppKey = _cachedFgAppKey;
            string fgTitle = _cachedFgTitle;
            List<AppTickItem> apps = _cachedApps;
            double appIntervalSec = _dashboardActive ? 2.2 : 4.0;
            if (_cachedApps.Count == 0 || (DateTime.UtcNow - _lastAppScan).TotalSeconds >= appIntervalSec)
            {
                apps = CollectApps(cpuWatts, gpuW, ramWatts, gpuByPid, out fgAppKey, out fgTitle);
                _cachedApps = apps;
                _cachedFgAppKey = fgAppKey;
                _cachedFgTitle = fgTitle;
                _lastAppScan = DateTime.UtcNow;
            }
            else
            {
                // Strip one-time icon payload on cached ticks to minimize JSON serialization
                foreach (var a in apps) a.iconBase64 = null;
            }

            // Compute sums (internal DC vs external monitors)
            double dcInternalWatts = components.Where(c => c.category != "display").Sum(c => c.watts);
            double displayWatts = components.Where(c => c.category == "display").Sum(c => c.watts);

            return new Dictionary<string, object>
            {
                { "ts", DateTimeOffset.UtcNow.ToUnixTimeMilliseconds() },
                { "cpuWatts", cpuWatts },
                { "cpuSensorReal", cpuSensorReal },
                { "cpuUtilPct", Math.Round(cpuUtilPct, 1) },
                { "gpuWatts", gpuW },
                { "gpuSensorReal", gpuSensorReal },
                { "gpuUtilPct", Math.Round(gpuUtil, 1) },
                { "gpuTempC", Math.Round(gpuTemp, 1) },
                { "ramWatts", ramWatts },
                { "ramUsedGb", Math.Round(memUsedGb, 2) },
                { "ramTotalGb", Math.Round(memTotalGb, 1) },
                { "diskPct", Math.Round(diskPct, 1) },
                { "dcInternalWatts", Math.Round(dcInternalWatts, 2) },
                { "displayWatts", Math.Round(displayWatts, 2) },
                { "idleSec", Math.Round(idleSec, 1) },
                { "userActive", userActive },
                { "foregroundAppKey", fgAppKey },
                { "foregroundTitle", fgTitle },
                { "isFullscreenApp", IsForegroundWindowFullscreen() },
                { "activePowerPlan", _activePowerPlan },
                { "currentRefreshHz", _currentRefreshHz },
                { "supportedRefreshRates", _supportedRefreshRates },
                { "components", components },
                { "apps", apps }
            };
        }

        private static List<AppTickItem> CollectApps(
            double totalCpuWatts,
            double totalGpuWatts,
            double totalRamWatts,
            Dictionary<int, double> gpuByPid,
            out string fgAppKey,
            out string fgTitle)
        {
            fgAppKey = "";
            fgTitle = "";

            // Resolve foreground window PID (including UWP ApplicationFrameHost unwrapping)
            int fgPid = 0;
            IntPtr hFg = NativeMethods.GetForegroundWindow();
            if (hFg != IntPtr.Zero)
            {
                uint pid;
                NativeMethods.GetWindowThreadProcessId(hFg, out pid);
                fgPid = (int)pid;

                var titleSb = new StringBuilder(256);
                NativeMethods.GetWindowText(hFg, titleSb, titleSb.Capacity);
                fgTitle = titleSb.ToString().Trim();

                try
                {
                    using (var fp = Process.GetProcessById(fgPid))
                    {
                        if (fp.ProcessName.Equals("ApplicationFrameHost", StringComparison.OrdinalIgnoreCase))
                        {
                            int realUwpPid = fgPid;
                            NativeMethods.EnumChildWindows(hFg, (child, lp) =>
                            {
                                uint cpid;
                                NativeMethods.GetWindowThreadProcessId(child, out cpid);
                                if (cpid != 0 && (int)cpid != fgPid)
                                {
                                    realUwpPid = (int)cpid;
                                    return false;
                                }
                                return true;
                            }, IntPtr.Zero);
                            fgPid = realUwpPid;
                        }
                    }
                }
                catch { }
            }

            var now = DateTime.UtcNow;
            double elapsedMs = Math.Max(200.0, (now - _prevProcTime).TotalMilliseconds);
            _prevProcTime = now;

            var nextCpu = new Dictionary<int, TimeSpan>();
            var grouped = new Dictionary<string, AppTickItem>(StringComparer.OrdinalIgnoreCase);

            foreach (var p in Process.GetProcesses())
            {
                try
                {
                    int pid = p.Id;
                    if (pid == 0) continue; // Idle process

                    string procName = p.ProcessName;
                    if (procName.Equals("Idle", StringComparison.OrdinalIgnoreCase)) continue;

                    double deltaCpuMs = 0;
                    try
                    {
                        var curCpu = p.TotalProcessorTime;
                        nextCpu[pid] = curCpu;
                        TimeSpan prevCpu;
                        if (_prevProcCpu.TryGetValue(pid, out prevCpu))
                        {
                            deltaCpuMs = Math.Max(0, (curCpu - prevCpu).TotalMilliseconds);
                        }
                    }
                    catch { }

                    double cpuPct = (deltaCpuMs / (elapsedMs * _cpuLogical)) * 100.0;
                    double gpuPct;
                    gpuByPid.TryGetValue(pid, out gpuPct);
                    double ramMb = p.WorkingSet64 / (1024.0 * 1024.0);
                    bool isFg = (pid == fgPid);

                    // Skip completely dormant tiny system daemons unless foreground or using GPU/CPU
                    if (!isFg && cpuPct < 0.05 && gpuPct < 0.1 && ramMb < 30.0) continue;

                    string exePath = TryGetProcessPath(pid);
                    string appKey = NormalizeAppKey(procName, exePath);
                    string displayName = GetFriendlyAppName(procName, exePath);

                    if (isFg) fgAppKey = appKey;

                    AppTickItem agg;
                    if (!grouped.TryGetValue(appKey, out agg))
                    {
                        agg = new AppTickItem
                        {
                            appKey = appKey,
                            name = displayName,
                            exeName = procName + ".exe",
                            exePath = exePath,
                            isForeground = isFg,
                            windowTitle = isFg ? fgTitle : ""
                        };
                        grouped[appKey] = agg;
                    }
                    agg.cpuPct += cpuPct;
                    agg.gpuPct += gpuPct;
                    agg.ramMb += ramMb;
                    if (isFg)
                    {
                        agg.isForeground = true;
                        agg.windowTitle = fgTitle;
                    }
                    if (string.IsNullOrEmpty(agg.exePath) && !string.IsNullOrEmpty(exePath))
                        agg.exePath = exePath;
                }
                catch { }
                finally
                {
                    p.Dispose();
                }
            }
            _prevProcCpu = nextCpu;

            // Anti-cheat fallback: kernel anti-cheat games (ZZZ, HSR, Valorant, etc.) can block
            // Process.TotalProcessorTime (AccessDenied -> cpuPct=0) while PDH GPU Engine still reports
            // active 3D GPU load. Ensure foreground GPU-heavy games still receive realistic CPU share.
            foreach (var app in grouped.Values)
            {
                if (app.isForeground && app.gpuPct >= 15.0 && app.cpuPct < 0.2)
                {
                    app.cpuPct = Math.Min(60.0, app.gpuPct * 0.45);
                }
            }

            // Distribute CPU, GPU, and RAM watts proportionally across active processes
            double sumCpu = Math.Max(0.1, grouped.Values.Sum(a => a.cpuPct));
            double sumGpu = grouped.Values.Sum(a => a.gpuPct);
            double sumRam = Math.Max(1.0, grouped.Values.Sum(a => a.ramMb));

            // Keep idle floor attributed smoothly: 75% proportional to CPU/GPU load + 25% to RAM/active footprint
            double dynamicCpuW = totalCpuWatts * 0.82;
            double baseCpuW = totalCpuWatts * 0.18;
            double dynamicGpuW = sumGpu > 0.2 ? totalGpuWatts * 0.85 : totalGpuWatts * 0.15;
            double baseGpuW = totalGpuWatts - dynamicGpuW;

            foreach (var app in grouped.Values)
            {
                double cpuShare = app.cpuPct / sumCpu;
                double ramShare = app.ramMb / sumRam;
                double gpuShare = sumGpu > 0.2 ? (app.gpuPct / sumGpu) : (app.isForeground ? 0.5 : ramShare * 0.5);

                app.cpuWatts = Math.Round(dynamicCpuW * cpuShare + baseCpuW * ramShare, 2);
                app.gpuWatts = Math.Round(dynamicGpuW * gpuShare + baseGpuW * (app.isForeground ? 0.35 : ramShare * 0.65), 2);
                double ramW = totalRamWatts * ramShare;
                app.watts = Math.Round(app.cpuWatts + app.gpuWatts + ramW, 2);
                app.cpuPct = Math.Round(Math.Min(100.0, app.cpuPct), 1);
                app.gpuPct = Math.Round(Math.Min(100.0, app.gpuPct), 1);
                app.ramMb = Math.Round(app.ramMb, 0);
            }

            // Return top 32 active apps by power (always including foreground app)
            var top = grouped.Values
                .OrderByDescending(a => a.isForeground ? 1 : 0)
                .ThenByDescending(a => a.watts)
                .Take(1)
                .Union(grouped.Values.OrderByDescending(a => a.watts).Take(32))
                .GroupBy(a => a.appKey)
                .Select(g => g.First())
                .OrderByDescending(a => a.watts)
                .Take(32)
                .ToList();

            // Attach PNG icon once per newly observed app
            foreach (var app in top)
            {
                if (!string.IsNullOrEmpty(app.exePath) && !_sentIcons.Contains(app.appKey))
                {
                    string icon = ExtractIconBase64(app.exePath);
                    if (!string.IsNullOrEmpty(icon))
                    {
                        app.iconBase64 = icon;
                        _sentIcons.Add(app.appKey);
                    }
                }
            }

            return top;
        }

        private static string TryGetProcessPath(int pid)
        {
            IntPtr h = NativeMethods.OpenProcess(NativeMethods.PROCESS_QUERY_LIMITED_INFORMATION, false, (uint)pid);
            if (h == IntPtr.Zero) return "";
            try
            {
                var sb = new StringBuilder(512);
                uint size = (uint)sb.Capacity;
                if (NativeMethods.QueryFullProcessImageName(h, 0, sb, ref size))
                    return sb.ToString();
            }
            catch { }
            finally { NativeMethods.CloseHandle(h); }
            return "";
        }

        private static string ExtractSteamFolderTitle(string exePath)
        {
            if (string.IsNullOrEmpty(exePath)) return null;
            var m = Regex.Match(exePath, @"steamapps[\\/]common[\\/]([^\\/]+)", RegexOptions.IgnoreCase);
            if (!m.Success) return null;
            string folder = m.Groups[1].Value.Trim();
            if (string.IsNullOrEmpty(folder) || folder.Equals("Steamworks Shared", StringComparison.OrdinalIgnoreCase))
                return null;
            return folder.Length > 42 ? folder.Substring(0, 42).Trim() : folder;
        }

        private static string NormalizeAppKey(string procName, string exePath)
        {
            string p = (procName ?? "unknown").ToLowerInvariant();
            if (p == "wattpulsesensor" || p == "wattpulse") return "wattpulse";
            if (p == "b1" || p == "b1-win64-shipping") return "black-myth-wukong";
            if (p == "apk2" || p == "apk2-win64-shipping") return "demon-slayer-2";
            if (p == "zenlesszonezero") return "zenless-zone-zero";
            if (p == "starrail") return "honkai-star-rail";
            if (p == "genshinimpact" || p == "yuanshen") return "genshin-impact";
            if (p == "nsunsc") return "naruto-storm-connections";
            if (p == "pcbs2") return "pc-building-sim-2";
            if (p == "forzahorizon6") return "forza-horizon-6";
            if (p == "forzahorizon5") return "forza-horizon-5";
            if (p == "bloodstrike") return "blood-strike";
            if (p == "valorant-win64-shipping" || p == "valorant") return "valorant";
            if (p == "hyphelper" || p == "hyp") return "hoyoplay";
            if (p == "msedgewebview2" || p == "msedge") return "msedge";
            if (p == "chrome") return "chrome";
            if (p == "firefox") return "firefox";
            if (p == "opera" || p == "operagx") return "opera";
            if (p == "code") return "vscode";
            if (p == "discord" || p == "update" && exePath.IndexOf("Discord", StringComparison.OrdinalIgnoreCase) >= 0) return "discord";
            if (p == "steamwebhelper" || p == "steam") return "steam";
            if (p == "webwallpaper64" || p == "webwallpaper32" || p == "wallpaper64" || p == "wallpaper32") return "wallpaper-engine";
            if (p == "msmpeng") return "windows-defender";
            if (p == "nvcontainer" || p == "nvidia overlay" || p == "nvidia share") return "nvidia";
            if (p == "svchost" || p == "system" || p == "system interrupts" || p == "dwm" || p == "csrss" || p == "audiodg" || p == "searchhost" || p == "shellexperiencehost" || p == "startmenuexperiencehost" || p == "runtimebroker")
                return "windows-system";

            string steamFolder = ExtractSteamFolderTitle(exePath);
            if (!string.IsNullOrEmpty(steamFolder) && p.EndsWith("-win64-shipping"))
            {
                string slug = Regex.Replace(steamFolder.ToLowerInvariant(), @"[^a-z0-9]+", "-").Trim('-');
                if (!string.IsNullOrEmpty(slug)) return slug;
            }
            return p;
        }

        private static string GetFriendlyAppName(string procName, string exePath)
        {
            string key = NormalizeAppKey(procName, exePath);
            if (key == "windows-system") return "Hệ thống Windows";
            if (key == "wattpulse") return "WattPulse";
            if (key == "black-myth-wukong") return "Black Myth: Wukong";
            if (key == "demon-slayer-2") return "Demon Slayer: Hinokami Chronicles 2";
            if (key == "zenless-zone-zero") return "Zenless Zone Zero";
            if (key == "honkai-star-rail") return "Honkai: Star Rail";
            if (key == "genshin-impact") return "Genshin Impact";
            if (key == "naruto-storm-connections") return "Naruto x Boruto Storm Connections";
            if (key == "pc-building-sim-2") return "PC Building Simulator 2";
            if (key == "forza-horizon-6") return "Forza Horizon 6";
            if (key == "forza-horizon-5") return "Forza Horizon 5";
            if (key == "blood-strike") return "Blood Strike";
            if (key == "valorant") return "VALORANT";
            if (key == "hoyoplay") return "HoYoPlay Launcher";
            if (key == "chrome") return "Google Chrome";
            if (key == "msedge") return "Microsoft Edge";
            if (key == "firefox") return "Mozilla Firefox";
            if (key == "opera") return "Opera GX";
            if (key == "vscode") return "Visual Studio Code";
            if (key == "discord") return "Discord";
            if (key == "steam") return "Steam";
            if (key == "wallpaper-engine") return "Wallpaper Engine";
            if (key == "windows-defender") return "Windows Security";
            if (key == "nvidia") return "NVIDIA Services";
            if (procName.Equals("explorer", StringComparison.OrdinalIgnoreCase)) return "File Explorer";
            if (procName.Equals("antigravity", StringComparison.OrdinalIgnoreCase)) return "Antigravity";
            if (procName.Equals("electron", StringComparison.OrdinalIgnoreCase)) return "WattPulse (Dev)";

            string steamFolder = ExtractSteamFolderTitle(exePath);
            if (!string.IsNullOrEmpty(steamFolder)) return steamFolder;

            if (!string.IsNullOrEmpty(exePath))
            {
                string cached;
                if (_friendlyNameCache.TryGetValue(exePath, out cached)) return cached;
                try
                {
                    var vi = FileVersionInfo.GetVersionInfo(exePath);
                    string name = !string.IsNullOrEmpty(vi.ProductName) ? vi.ProductName.Trim() : (!string.IsNullOrEmpty(vi.FileDescription) ? vi.FileDescription.Trim() : procName);
                    if (name.Length > 42) name = name.Substring(0, 42).Trim();
                    if (string.IsNullOrEmpty(name)) name = procName;
                    _friendlyNameCache[exePath] = name;
                    return name;
                }
                catch { }
            }

            if (procName.Length > 1)
                return char.ToUpper(procName[0]) + procName.Substring(1);
            return procName;
        }

        private static Dictionary<string, object> CollectWindowsHistoryBackfill(int daysBack)
        {
            var now = DateTime.Now;
            var since = now.AddDays(-daysBack);
            var rawEvents = new List<Tuple<DateTime, bool>>(); // (localTime, isPowerOn)

            try
            {
                long windowMs = (long)TimeSpan.FromDays(daysBack + 2).TotalMilliseconds;
                string xpath = string.Format(
                    "*[System[TimeCreated[timediff(@SystemTime) <= {0}] and (" +
                    "(Provider[@Name='Microsoft-Windows-Kernel-General'] and (EventID=12 or EventID=13)) or " +
                    "(Provider[@Name='Microsoft-Windows-Kernel-Power'] and (EventID=41 or EventID=42)) or " +
                    "(Provider[@Name='Microsoft-Windows-Power-Troubleshooter'] and EventID=1) or " +
                    "(Provider[@Name='EventLog'] and (EventID=6005 or EventID=6006 or EventID=6008)) or " +
                    "(Provider[@Name='User32'] and EventID=1074)" +
                    ")]]",
                    windowMs);

                var query = new EventLogQuery("System", PathType.LogName, xpath);
                using (var reader = new EventLogReader(query))
                {
                    EventRecord rec;
                    while ((rec = reader.ReadEvent()) != null)
                    {
                        using (rec)
                        {
                            if (!rec.TimeCreated.HasValue) continue;
                            DateTime t = rec.TimeCreated.Value;
                            int id = rec.Id;
                            // True wake/boot events (intentionally excluding Kernel-Power 107 whose timestamp precedes RTC sync on Fast Startup)
                            bool isOn = (id == 12 || id == 6005 || id == 1);
                            rawEvents.Add(Tuple.Create(t, isOn));
                        }
                    }
                }
            }
            catch (Exception ex)
            {
                Console.Error.WriteLine("[WattPulseSensor] EventLog query warning: " + ex.Message);
            }

            rawEvents.Sort((a, b) => a.Item1.CompareTo(b.Item1));

            // Reconstruct clean non-overlapping [start, end] ON intervals
            var sessions = new List<Tuple<DateTime, DateTime>>();
            DateTime? curStart = null;
            foreach (var ev in rawEvents)
            {
                if (ev.Item2)
                {
                    if (!curStart.HasValue) curStart = ev.Item1;
                }
                else
                {
                    if (curStart.HasValue && ev.Item1 > curStart.Value)
                    {
                        var dur = ev.Item1 - curStart.Value;
                        // Guard against corrupted/missing shutdown logs spanning > 48h continuously
                        if (dur.TotalHours <= 48)
                        {
                            sessions.Add(Tuple.Create(curStart.Value, ev.Item1));
                        }
                        else
                        {
                            sessions.Add(Tuple.Create(ev.Item1.AddHours(-4), ev.Item1));
                        }
                    }
                    curStart = null;
                }
            }

            DateTime currentSessionStart = curStart.HasValue ? curStart.Value : now.AddMilliseconds(-Environment.TickCount);
            if (currentSessionStart < now && (now - currentSessionStart).TotalHours <= 72)
            {
                sessions.Add(Tuple.Create(currentSessionStart, now));
            }
            else
            {
                currentSessionStart = now.AddHours(-1);
                sessions.Add(Tuple.Create(currentSessionStart, now));
            }

            // Slice every session cleanly into per-day, per-hour active seconds
            var hourBuckets = new Dictionary<string, int[]>(); // YYYY-MM-DD -> int[24] active seconds
            foreach (var sess in sessions)
            {
                DateTime s = sess.Item1 < since ? since : sess.Item1;
                DateTime e = sess.Item2 > now ? now : sess.Item2;
                if (e <= s) continue;

                DateTime cursor = s;
                while (cursor < e)
                {
                    DateTime nextHour = new DateTime(cursor.Year, cursor.Month, cursor.Day, cursor.Hour, 0, 0, cursor.Kind).AddHours(1);
                    DateTime sliceEnd = nextHour < e ? nextHour : e;
                    int secs = (int)Math.Round((sliceEnd - cursor).TotalSeconds);
                    if (secs > 0)
                    {
                        string dayKey = cursor.ToString("yyyy-MM-dd");
                        int[] arr;
                        if (!hourBuckets.TryGetValue(dayKey, out arr))
                        {
                            arr = new int[24];
                            hourBuckets[dayKey] = arr;
                        }
                        arr[cursor.Hour] = Math.Min(3600, arr[cursor.Hour] + secs);
                    }
                    cursor = sliceEnd;
                }
            }

            // Collect Task Manager cumulative CPU time + runtime for all currently running processes since boot/session start
            var procAgg = new Dictionary<string, Dictionary<string, object>>(StringComparer.OrdinalIgnoreCase);
            var icons = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);

            foreach (var p in Process.GetProcesses())
            {
                try
                {
                    if (p.Id == 0) continue;
                    string procName = p.ProcessName;
                    if (procName.Equals("Idle", StringComparison.OrdinalIgnoreCase)) continue;

                    double cpuSec = 0;
                    DateTime startTime = currentSessionStart;
                    try { cpuSec = p.TotalProcessorTime.TotalSeconds; } catch { continue; }
                    try { startTime = p.StartTime; } catch { }

                    if (cpuSec < 0.8) continue;

                    string exePath = TryGetProcessPath(p.Id);
                    string appKey = NormalizeAppKey(procName, exePath);
                    string displayName = GetFriendlyAppName(procName, exePath);

                    DateTime effectiveStart = startTime > currentSessionStart ? startTime : currentSessionStart;
                    double runSec = Math.Max(1.0, (now - effectiveStart).TotalSeconds);

                    if (!string.IsNullOrEmpty(exePath) && !icons.ContainsKey(appKey))
                    {
                        string ic = ExtractIconBase64(exePath);
                        if (!string.IsNullOrEmpty(ic)) icons[appKey] = ic;
                    }

                    Dictionary<string, object> row;
                    if (!procAgg.TryGetValue(appKey, out row))
                    {
                        row = new Dictionary<string, object>
                        {
                            { "appKey", appKey },
                            { "name", displayName },
                            { "exeName", procName + ".exe" },
                            { "cpuSec", cpuSec },
                            { "runtimeSec", runSec },
                            { "ramMb", Math.Round(p.WorkingSet64 / (1024.0 * 1024.0), 0) }
                        };
                        procAgg[appKey] = row;
                    }
                    else
                    {
                        row["cpuSec"] = (double)row["cpuSec"] + cpuSec;
                        row["runtimeSec"] = Math.Max((double)row["runtimeSec"], runSec);
                        row["ramMb"] = (double)row["ramMb"] + Math.Round(p.WorkingSet64 / (1024.0 * 1024.0), 0);
                    }
                }
                catch { }
                finally { p.Dispose(); }
            }

            // Also harvest real game/app icons from Windows MuiCache so recently played games
            // (even when closed right now) immediately display their authentic icons.
            try
            {
                using (var mui = Microsoft.Win32.Registry.CurrentUser.OpenSubKey(@"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache"))
                {
                    if (mui != null)
                    {
                        int harvested = 0;
                        foreach (string valName in mui.GetValueNames())
                        {
                            if (harvested >= 80) break;
                            if (!valName.EndsWith(".FriendlyAppName", StringComparison.OrdinalIgnoreCase)) continue;
                            string exePath = valName.Substring(0, valName.Length - ".FriendlyAppName".Length);
                            if (!exePath.EndsWith(".exe", StringComparison.OrdinalIgnoreCase)) continue;
                            if (exePath.IndexOf(@"\Windows\System32\", StringComparison.OrdinalIgnoreCase) >= 0) continue;
                            if (exePath.IndexOf(@"\Windows\SysWOW64\", StringComparison.OrdinalIgnoreCase) >= 0) continue;
                            if (!File.Exists(exePath)) continue;
                            string procBase = Path.GetFileNameWithoutExtension(exePath);
                            string key = NormalizeAppKey(procBase, exePath);
                            if (string.IsNullOrEmpty(key) || icons.ContainsKey(key)) continue;
                            string ic = ExtractIconBase64(exePath);
                            if (!string.IsNullOrEmpty(ic))
                            {
                                icons[key] = ic;
                                harvested++;
                            }
                        }
                    }
                }
            }
            catch { }

            var topProcs = procAgg.Values
                .OrderByDescending(r => (double)r["cpuSec"])
                .Take(25)
                .ToList();

            var dayList = new List<Dictionary<string, object>>();
            foreach (var kv in hourBuckets.OrderBy(k => k.Key))
            {
                dayList.Add(new Dictionary<string, object>
                {
                    { "date", kv.Key },
                    { "hourActiveSec", kv.Value }
                });
            }

            return new Dictionary<string, object>
            {
                { "generatedAt", DateTimeOffset.UtcNow.ToUnixTimeMilliseconds() },
                { "currentSessionStartMs", new DateTimeOffset(currentSessionStart).ToUnixTimeMilliseconds() },
                { "sessionCount", sessions.Count },
                { "days", dayList },
                { "taskManagerProcesses", topProcs },
                { "appIcons", icons }
            };
        }

        private static string ExtractIconBase64(string exePath)
        {
            string cached;
            if (_iconCache.TryGetValue(exePath, out cached)) return cached;
            try
            {
                if (!File.Exists(exePath)) return "";
                using (var icon = Icon.ExtractAssociatedIcon(exePath))
                {
                    if (icon == null) return "";
                    using (var srcBmp = icon.ToBitmap())
                    using (var dst = new Bitmap(36, 36, PixelFormat.Format32bppArgb))
                    using (var g = Graphics.FromImage(dst))
                    using (var ms = new MemoryStream())
                    {
                        g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                        g.SmoothingMode = SmoothingMode.AntiAlias;
                        g.DrawImage(srcBmp, 0, 0, 36, 36);
                        dst.Save(ms, ImageFormat.Png);
                        string dataUri = "data:image/png;base64," + Convert.ToBase64String(ms.ToArray());
                        _iconCache[exePath] = dataUri;
                        return dataUri;
                    }
                }
            }
            catch
            {
                _iconCache[exePath] = "";
                return "";
            }
        }
    }
}
