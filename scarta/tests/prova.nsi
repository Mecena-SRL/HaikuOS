; Il programma di installazione delle prove. Dalla cartella `scarta/tests`, con NSIS 3 di Ubuntu:
; for c in "/SOLID lzma" zlib "/SOLID bzip2"; do n=${c#* }; makensis -V1 "-DCOME=$c" -DN=$n $([ $n = zlib ] && echo -DANSI) prova.nsi; done
; E il pacchetto .msi: wixl -a x64 -o prova.msi prova.wxs
!ifdef ANSI
Unicode false
!else
Unicode true
!endif
SetCompressor ${COME}
Name "Prova Uno"
OutFile "prova-${N}.exe"
InstallDir "$PROGRAMFILES64\Prova Uno"
!include x64.nsh
Page directory
Page instfiles
LoadLanguageFile "${NSISDIR}\Contrib\Language files\Italian.nlf"
LangString DOVE ${LANG_ITALIAN} "Appunti"
Var Cart
Section "Uno"
  SetOutPath "$INSTDIR"
  File "/oname=finestra.exe" ..\..\apps\bin\win-ciao-x86_64.exe
  File "/oname=System.txt" prova.wxs
  SetOutPath "$INSTDIR\bin"
  ; Chi sceglie fra 32 e 64 bit: resta quello a 64.
  ${If} ${RunningX64}
    File "/oname=ciao.exe" ..\..\apps\bin\win-ciao-x86_64.exe
  ${Else}
    File "/oname=ciao.exe" prova.wxs
  ${EndIf}
  StrCpy $Cart "$INSTDIR\dati"
  SetOutPath "$Cart"
  File "/oname=$(DOVE).txt" prova.wxs
  SetOutPath "$SYSDIR"
  File "/oname=mia.dll" prova.wxs
  File "/oname=$PLUGINSDIR\via.txt" prova.wxs
  CreateDirectory "$SMPROGRAMS\Prova Uno"
  CreateShortCut "$SMPROGRAMS\Prova Uno\La finestra.lnk" "$INSTDIR\finestra.exe"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Prova" "DisplayName" "Prova Uno"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Prova" "DisplayVersion" "1.2.3"
  WriteUninstaller "$INSTDIR\togli.exe"
SectionEnd
Section "Uninstall"
  Delete "$INSTDIR\togli.exe"
SectionEnd
