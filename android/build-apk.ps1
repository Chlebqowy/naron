<#
.SYNOPSIS
  Ensures Android SDK + Gradle exist (user-scope), builds the Rust egui UI via cargo-ndk,
  and compiles app-native-debug.apk (Naron, io.github.chlebqowy.naron).
  Pass -Install to push via adb (-Serial <adb serial> to pick a device).
#>
param(
  [switch]$Install,
  [string]$Serial = "",
  [ValidateSet("all", "arm", "arm64", "x86", "x86_64")]
  [string]$Abi = "all"
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
$RootDir = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$BridgeDir = Join-Path $RootDir "bridge"
$AndroidDir = Join-Path $RootDir "android"

# The bridge files and their build tag are bundled by Gradle (bundleBridge in app/build.gradle.kts).

# 2. Ensure Android SDK (user-scope)
$SdkRoot = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { Join-Path $env:LOCALAPPDATA "Android\Sdk" }
$env:ANDROID_HOME = $SdkRoot
$env:ANDROID_SDK_ROOT = $SdkRoot
$SdkManager = Join-Path $SdkRoot "cmdline-tools\latest\bin\sdkmanager.bat"

if (-not (Test-Path $SdkManager)) {
  Write-Host "=== 2. Installing Android cmdline-tools (user-scope) ===" -ForegroundColor Cyan
  $zipPath = Join-Path $env:TEMP "android-cmdline-tools.zip"
  $extractDir = Join-Path $env:TEMP "android-cmdline-extract"
  curl.exe -fsSL "https://dl.google.com/android/repository/commandlinetools-win-11076708_latest.zip" -o $zipPath
  Remove-Item -Recurse -Force $extractDir -ErrorAction SilentlyContinue
  Expand-Archive -Path $zipPath -DestinationPath $extractDir -Force
  New-Item -ItemType Directory -Force -Path (Join-Path $SdkRoot "cmdline-tools") | Out-Null
  Move-Item -Force (Join-Path $extractDir "cmdline-tools") (Join-Path $SdkRoot "cmdline-tools\latest")
  Remove-Item $zipPath -Force -ErrorAction SilentlyContinue
  Remove-Item -Recurse -Force $extractDir -ErrorAction SilentlyContinue
}

if (-not (Test-Path (Join-Path $SdkRoot "platforms\android-35"))) {
  Write-Host "=== 3. Installing Android platform 35 & build-tools 35.0.0 ===" -ForegroundColor Cyan
  ("y`n" * 10) | & $SdkManager "--sdk_root=$SdkRoot" "platforms;android-35" "build-tools;35.0.0"
}

# 3. Ensure Gradle 8.11.1 (user-scope)
$GradleHome = Join-Path $env:LOCALAPPDATA "gradle-8.11.1"
$GradleBin = Join-Path $GradleHome "bin\gradle.bat"
if (-not (Test-Path $GradleBin)) {
  Write-Host "=== 4. Downloading Gradle 8.11.1 (user-scope) ===" -ForegroundColor Cyan
  $gZip = Join-Path $env:TEMP "gradle-8.11.1-bin.zip"
  curl.exe -fsSL "https://services.gradle.org/distributions/gradle-8.11.1-bin.zip" -o $gZip
  Expand-Archive -Path $gZip -DestinationPath $env:LOCALAPPDATA -Force
  Remove-Item $gZip -Force -ErrorAction SilentlyContinue
}

# Write local.properties for Gradle
$escapedSdk = $SdkRoot.Replace("\", "\\")
Set-Content -Path (Join-Path $AndroidDir "local.properties") -Value "sdk.dir=$escapedSdk"

# 4. Rust egui UI (EguiActivity): libnaron_egui.so for arm64 phones and/or x86_64 emulators.
# Needs the NDK (Sdk\ndk\<ver>), rustup targets aarch64/x86_64-linux-android and cargo-ndk.
$ndkTargets = switch ($Abi) {
  { $_ -in @("arm", "arm64") } { @("-t", "arm64-v8a") }
  { $_ -in @("x86", "x86_64") } { @("-t", "x86_64") }
  default { @("-t", "arm64-v8a", "-t", "x86_64") }
}
Write-Host "=== 4. Building the egui UI (cargo ndk, ABI: $Abi) ===" -ForegroundColor Cyan
$NdkDir = Get-ChildItem (Join-Path $SdkRoot "ndk") -Directory -ErrorAction SilentlyContinue | Sort-Object Name | Select-Object -Last 1
if (-not $NdkDir) { throw "No Android NDK in $SdkRoot\ndk (see PLAN-egui-android.md S1)" }
$env:ANDROID_NDK_HOME = $NdkDir.FullName
Push-Location (Join-Path $RootDir "android-egui")
cargo ndk @ndkTargets -P 26 -o (Join-Path $AndroidDir "app\src\native\jniLibs") build --release --lib
$cargoExit = $LASTEXITCODE
Pop-Location
if ($cargoExit -ne 0) {
  throw "cargo ndk build failed (exit $cargoExit)"
}

Write-Host "=== 5. Building debug APK ===" -ForegroundColor Cyan
Push-Location $AndroidDir
& $GradleBin assembleNativeDebug --no-daemon
$gradleExit = $LASTEXITCODE
Pop-Location
if ($gradleExit -ne 0) {
  throw "Gradle build failed (exit $gradleExit)"
}

$ApkPaths = @((Join-Path $AndroidDir "app\build\outputs\apk\native\debug\app-native-debug.apk"))
foreach ($apk in $ApkPaths) {
  if (-not (Test-Path $apk)) { throw "APK build did not produce $apk" }
  Write-Host "APK built successfully: $apk" -ForegroundColor Green
}

if ($Install) {
  $adbArgs = if ($Serial) { @("-s", $Serial) } else { @() }
  foreach ($apk in $ApkPaths) {
    Write-Host "Installing $apk via adb..." -ForegroundColor Cyan
    adb @adbArgs install -r $apk
  }
}
