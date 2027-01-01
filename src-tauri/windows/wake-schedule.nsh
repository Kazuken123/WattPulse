!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
    ${If} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
      ClearErrors
      ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --remove-wake-schedule' $0
      ${If} ${Errors}
      ${OrIf} $0 != 0
        DetailPrint "WattPulse could not verify scheduled wake removal."
        MessageBox MB_OK|MB_ICONEXCLAMATION "WattPulse không xác nhận được việc xóa lịch đánh thức của tài khoản này trong Windows Task Scheduler." /SD IDOK
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend
