@echo off
setlocal
pushd "%~dp0..\.."
if errorlevel 1 exit /b 1
set "out=ide\dist\X-Desktop"
if not "%~2"=="" set "out=%~2"
set "bin=%~1"
if not defined bin set "bin=ide\dist\X"
if not exist "%out%\guide" mkdir "%out%\guide"
for %%i in (x.exe xhost.exe xtest.exe) do (
    copy /y "%bin%\%%i" "%out%\%%i" >nul || goto failed
)
if not exist "%out%\guide\references" mkdir "%out%\guide\references"
copy /y "skills\x-lang\references\*.md" "%out%\guide\references\" >nul || goto failed
copy /y "skills\x-lang\SKILL.md" "%out%\guide\SKILL.md" >nul || goto failed
"%out%\x.exe" build ide\x --offline --locked --out "%out%" || goto failed
"%out%\x.exe" build ide\controller --offline --locked --out "target\desktop-controller" || goto failed
for %%i in (controller.Dictate.xs controller.Dictate.tools.json controller.Configuration.xs controller.Configuration.tools.json controller.Editor.xs controller.Editor.tools.json) do copy /y "target\desktop-controller\%%i" "%out%\%%i" >nul || goto failed
"%out%\x.exe" build ide\recovery --offline --locked --out "target\desktop-recovery" || goto failed
for %%i in (recovery.Permissions.xs recovery.Permissions.tools.json recovery.Archive.xs recovery.Archive.tools.json) do copy /y "target\desktop-recovery\%%i" "%out%\%%i" >nul || goto failed
cargo build --locked --release -p x_mic --bin x-dictate --target-dir ide\target\desktop || goto failed
copy /y "ide\target\desktop\release\x-dictate.exe" "%out%\x-dictate.exe" >nul || goto failed
cargo build --locked --release --manifest-path ide\desktop\Cargo.toml -p xstudio -p x_document -p x_capture --target-dir ide\target\desktop || goto failed
copy /y "ide\target\desktop\release\x-capture.exe" "%out%\x-capture.exe" >nul || goto failed
copy /y "ide\target\desktop\release\x-document.exe" "%out%\x-document.exe" >nul || goto failed
copy /y "ide\target\desktop\release\xstudio.exe" "%out%\xstudio.exe" >nul || goto failed
copy /y "ide\desktop\App.cmd" "%out%\App.cmd" >nul || goto failed
echo %CD%\%out%\xstudio.exe
popd
exit /b 0
:failed
popd
exit /b 1
