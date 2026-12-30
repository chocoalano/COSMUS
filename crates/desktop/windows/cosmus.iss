; Installer per pengguna, tanpa hak administrator. Dirakit oleh scripts/rilis-windows.sh dengan Inno Setup 6.
#ifndef Versi
  #error Versi harus diisi lewat /DVersi
#endif

[Setup]
AppId={{7B1E6C52-6B0B-4E0B-9C55-1D1D0B7C05A6}
AppName=COSMUS
AppVersion={#Versi}
AppPublisher=COSMUS
DefaultDirName={autopf}\COSMUS
DefaultGroupName=COSMUS
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.22000
SetupIconFile=..\..\..\assets\app\cosmus.ico
UninstallDisplayIcon={app}\cosmus.exe
OutputDir=..\..\..\rilis
OutputBaseFilename={#Berkas}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; Data kerja pengguna tidak dihapus saat aplikasinya dicopot.

[InstallDelete]
; COSMUS menolak folder runtime yang berisi file selain miliknya, misalnya sisa dari versi sebelumnya.
Type: filesandordirs; Name: "{app}\runtime"

[Files]
Source: "{#Binari}"; DestDir: "{app}"; DestName: "cosmus.exe"; Flags: ignoreversion
Source: "{#Lisensi}"; DestDir: "{app}"; DestName: "LISENSI-PIHAK-KETIGA.txt"; Flags: ignoreversion
; Pustaka C++ milik Microsoft, yang dibutuhkan cosmus.exe dan runtime-nya. Tidak semua komputer memilikinya.
Source: "{#Runtime}\msvcp140.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Runtime}\vcruntime140*.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Runtime}\*"; DestDir: "{app}\runtime"; Flags: ignoreversion

[Icons]
Name: "{group}\COSMUS"; Filename: "{app}\cosmus.exe"

[Run]
Filename: "{app}\cosmus.exe"; Description: "Buka COSMUS"; Flags: nowait postinstall skipifsilent
