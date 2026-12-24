; Quem escreve na pasta do programa pode trocar a aplicação, que é quem confirma o resto. Fora de
; Program Files, isso pode ser qualquer pessoa.
!macro NSIS_HOOK_PREINSTALL
  GetFullPathName $0 "$INSTDIR"
  StrLen $1 "$PROGRAMFILES64\"
  StrCpy $2 "$0" $1
  ${If} $2 != "$PROGRAMFILES64\"
    SetOutPath "$TEMP"
    RMDir "$INSTDIR"
    MessageBox MB_ICONSTOP|MB_OK "O ForenSight só pode ser instalado dentro de $PROGRAMFILES64, onde só um administrador escreve." /SD IDOK
    SetErrorLevel 2
    Abort
  ${EndIf}
  !insertmacro FORENSIGHT_CLOSE
!macroend

; O Tauri só fecha a aplicação. O broker acaba logo a seguir, mas até lá o seu ficheiro está em uso,
; e em modo silencioso o NSIS saltava-o sem dizer nada.
!macro FORENSIGHT_CLOSE
  !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  ; Fechar um processo que já está a acabar dá erro, e a instalação parava: espera-se até 10 s.
  ${If} ${FileExists} "$INSTDIR\forensight-runtime.exe"
    ${For} $0 1 40
      ClearErrors
      FileOpen $1 "$INSTDIR\forensight-runtime.exe" a
      ${IfNot} ${Errors}
        FileClose $1
        ${ExitFor}
      ${EndIf}
      Sleep 250
    ${Next}
  ${EndIf}
  !insertmacro CheckIfAppIsRunning "$INSTDIR\forensight-runtime.exe" "${PRODUCTNAME}"
!macroend

; Os casos estão na pasta que o desinstalador do Tauri apaga quando se escolhe eliminar os dados da
; aplicação, ou com /DELETEAPPDATA. Aqui, já depois dessa escolha, ela deixa de valer.
!macro NSIS_HOOK_PREUNINSTALL
  StrCpy $DeleteAppDataCheckboxState 0
  !insertmacro FORENSIGHT_CLOSE
!macroend
