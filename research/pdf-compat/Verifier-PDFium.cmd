@echo off
setlocal
rem Test synthetique uniquement. Aucun PDF ni parametre utilisateur.
if exist "%~dp0pseudocraft-lpac-bootstrap.exe" "%~dp0pseudocraft-windows-sandbox-probe.exe" diagnose-startup
"%~dp0pseudocraft-windows-sandbox-probe.exe" qualify --worker "%~dp0pseudocraft-pdfium-worker.exe" --library "%~dp0pdfium.dll"
set "RESULT=%ERRORLEVEL%"
if "%RESULT%"=="0" echo Frontiere du kit synthetique attestee sur ce poste. Ne pas utiliser avec des documents prives.
if not "%RESULT%"=="0" echo Qualification echouee. Copiez les lignes qualification_check, qualification_diagnostic et synthetic qualification failed, sans changer les protections.
pause
exit /b %RESULT%
