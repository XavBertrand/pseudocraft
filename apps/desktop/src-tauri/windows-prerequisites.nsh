; Check, but do not bootstrap or install either Windows runtime.
!define PC_PREREQUISITE_EXE "${__FILEDIR__}\..\..\..\target\experimental-package\PseudoCraft-Prerequisites.exe"
!macro NSIS_HOOK_PREINSTALL
  InitPluginsDir
  SetOutPath "$PLUGINSDIR"
  File "/oname=pc-prerequisite-check.exe" "${PC_PREREQUISITE_EXE}"
  ; Restore the upstream install section's explicit destination.
  ; An indirect register here also obscures the layout in static NSIS extraction.
  SetOutPath "$INSTDIR"
  ${If} ${Silent}
    ExecWait '"$PLUGINSDIR\pc-prerequisite-check.exe" --probe' $0
    IfErrors pc_prereq_error
  ${Else}
    ExecWait '"$PLUGINSDIR\pc-prerequisite-check.exe" --check' $0
    IfErrors pc_prereq_error
  ${EndIf}
  StrCmp $0 0 pc_prereq_done
  SetErrorLevel $0
  Quit
  pc_prereq_error:
    IfSilent +2
    MessageBox MB_OK|MB_ICONSTOP "Impossible de vérifier les prérequis Windows. / Windows prerequisites could not be checked."
    SetErrorLevel 5
    Quit
  pc_prereq_done:
!macroend
