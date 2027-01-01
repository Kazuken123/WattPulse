!macro NSIS_HOOK_POSTINSTALL
  ${If} $UpdateMode <> 1
    !insertmacro WATTPULSE_CLEAR_CHANNEL
    ${IfNot} ${Silent}
    ${AndIf} $PassiveMode <> 1
      MessageBox MB_YESNO|MB_DEFBUTTON2 "Bạn đã tải bộ cài trực tiếp từ GitHub WattPulse và muốn dùng kênh cập nhật GitHub?" IDNO wattpulse_channel_done
      WriteRegStr HKCU "Software\WattPulse\Distribution" "NsisExecutable" "$INSTDIR\wattpulse.exe"
      wattpulse_channel_done:
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    !insertmacro WATTPULSE_CLEAR_CHANNEL
  ${EndIf}
!macroend

!macro WATTPULSE_CLEAR_CHANNEL
  ReadRegStr $R9 HKCU "Software\WattPulse\Distribution" "NsisExecutable"
  ${If} $R9 == "$INSTDIR\wattpulse.exe"
    DeleteRegValue HKCU "Software\WattPulse\Distribution" "NsisExecutable"
    DeleteRegKey /ifempty HKCU "Software\WattPulse\Distribution"
  ${EndIf}
!macroend
