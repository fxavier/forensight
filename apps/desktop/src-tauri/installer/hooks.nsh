; Os casos estão na pasta que o desinstalador do Tauri apaga quando se escolhe eliminar os dados da
; aplicação, ou com /DELETEAPPDATA. Aqui, já depois dessa escolha, ela deixa de valer.
!macro NSIS_HOOK_PREUNINSTALL
  StrCpy $DeleteAppDataCheckboxState 0
!macroend
