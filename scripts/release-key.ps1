# The Android release key's password, kept in Windows Credential Manager as "OpenIPTV release key".
#
#   powershell -File scripts/release-key.ps1 get     prints it, for scripts/package.sh
#   powershell -File scripts/release-key.ps1 new     makes the key at ~/OpenIPTV-keys/openiptv-release.jks
#                                                     with a new random password, once
#
# The key never belongs in the repository. Keep a second copy of the folder somewhere other than
# this computer: without it, the TVs cannot take an update without uninstalling the app.
param([Parameter(Mandatory = $true)][ValidateSet("get", "new")][string]$Action)
$ErrorActionPreference = "Stop"

Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class ReleaseKeyVault {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct Credential {
        public int Flags; public int Type; public string TargetName; public string Comment;
        public long LastWritten; public int CredentialBlobSize; public IntPtr CredentialBlob;
        public int Persist; public int AttributeCount; public IntPtr Attributes;
        public string TargetAlias; public string UserName;
    }
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CredRead(string target, int type, int flags, out IntPtr credential);
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CredWrite(ref Credential credential, int flags);
    [DllImport("advapi32.dll")]
    static extern void CredFree(IntPtr buffer);
    public static string Read(string target) {
        IntPtr found;
        if (!CredRead(target, 1, 0, out found)) return null;
        try {
            var credential = (Credential)Marshal.PtrToStructure(found, typeof(Credential));
            return Marshal.PtrToStringUni(credential.CredentialBlob, credential.CredentialBlobSize / 2);
        } finally { CredFree(found); }
    }
    public static void Write(string target, string user, string secret) {
        var bytes = Encoding.Unicode.GetBytes(secret);
        var credential = new Credential { Type = 1, TargetName = target, UserName = user, Persist = 2, CredentialBlobSize = bytes.Length };
        credential.CredentialBlob = Marshal.AllocHGlobal(bytes.Length);
        try {
            Marshal.Copy(bytes, 0, credential.CredentialBlob, bytes.Length);
            if (!CredWrite(ref credential, 0)) throw new ComponentModelException();
        } finally { Marshal.FreeHGlobal(credential.CredentialBlob); }
    }
    class ComponentModelException : Exception { public ComponentModelException() : base("Credential Manager did not take the password.") {} }
}
"@

$target = "OpenIPTV release key"
$folder = Join-Path $env:USERPROFILE "OpenIPTV-keys"
$keystore = Join-Path $folder "openiptv-release.jks"

if ($Action -eq "get") {
    $secret = [ReleaseKeyVault]::Read($target)
    if (-not $secret) { [Console]::Error.WriteLine("No release key password in Credential Manager."); exit 1 }
    [Console]::Out.Write($secret)
    exit 0
}

if (Test-Path $keystore) { [Console]::Error.WriteLine("$keystore already exists. Not replacing it."); exit 1 }
New-Item -ItemType Directory -Force $folder | Out-Null
# Letters and digits only, 32 of them, from the system's secure random source.
$alphabet = [char[]]"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789"
$bytes = New-Object byte[] 32
[System.Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
$secret = -join ($bytes | ForEach-Object { $alphabet[$_ % $alphabet.Length] })
$keytool = Join-Path $(if ($env:JAVA_HOME) { $env:JAVA_HOME } else { "C:\Program Files\Android\Android Studio\jbr" }) "bin\keytool.exe"
# The password reaches keytool through the environment, not its command line.
$env:OPENIPTV_NEW_KEY_PASS = $secret
# keytool reports progress on stderr, which Windows PowerShell would otherwise take as a failure.
$ErrorActionPreference = "Continue"
& $keytool -genkeypair -keystore $keystore -storetype PKCS12 -alias openiptv -keyalg RSA -keysize 4096 -validity 10000 `
    -dname "CN=OpenIPTV Player" -storepass:env OPENIPTV_NEW_KEY_PASS -keypass:env OPENIPTV_NEW_KEY_PASS 2>$null | Out-Null
$ErrorActionPreference = "Stop"
Remove-Item Env:OPENIPTV_NEW_KEY_PASS
if (-not (Test-Path $keystore)) { [Console]::Error.WriteLine("keytool did not make the key."); exit 1 }
[ReleaseKeyVault]::Write($target, "openiptv", $secret)
Write-Output "Made $keystore, with its password in Credential Manager as '$target'."
