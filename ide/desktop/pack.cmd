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
python -X utf8 tools\ide_text.py make || goto failed
call :images "ide" "%out%" || goto failed
call :images "target\ide-en" "%out%\en" || goto failed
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

:images
"%out%\x.exe" build "%~1\x" --offline --locked --out "%~2" || exit /b 1
"%out%\x.exe" build "%~1\controller" --offline --locked --out "target\desktop-controller" || exit /b 1
for %%i in (controller.Dictate.xs controller.Dictate.tools.json controller.Configuration.xs controller.Configuration.tools.json controller.Editor.xs controller.Editor.tools.json) do copy /y "target\desktop-controller\%%i" "%~2\%%i" >nul || exit /b 1
"%out%\x.exe" build "%~1\recovery" --offline --locked --out "target\desktop-recovery" || exit /b 1
for %%i in (recovery.Permissions.xs recovery.Permissions.tools.json recovery.Archive.xs recovery.Archive.tools.json) do copy /y "target\desktop-recovery\%%i" "%~2\%%i" >nul || exit /b 1
exit /b 0
