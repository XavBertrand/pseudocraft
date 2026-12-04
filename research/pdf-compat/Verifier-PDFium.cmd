@echo off
setlocal
rem Test synthetique uniquement. Aucun PDF ni parametre utilisateur.
"%~dp0pseudocraft-windows-sandbox-probe.exe" qualify --worker "%~dp0pseudocraft-pdfium-worker.exe" --library "%~dp0pdfium.dll"
set "RESULT=%ERRORLEVEL%"
if "%RESULT%"=="0" echo Qualification synthetique reussie. Ne pas utiliser avec des documents prives.
if not "%RESULT%"=="0" echo Qualification echouee. Ne pas modifier le pare-feu, les droits ou les exemptions.
pause
exit /b %RESULT%
