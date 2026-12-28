//! Quello che HaikuOS non ha, o non ancora, ma che un programma grande chiede lo stesso: lettori d'impronte, criteri di dominio, schede 3D,
//! stampanti… Risponde «non c'è», e il programma va avanti senza. Più i permessi (`ACL`), che nella sandbox non decidono niente:
//! le strutture sono quelle vere, chi le guarda le trova in ordine.
use crate::k32::{err, LocalAlloc};
use crate::shell::{CopySid, GetLengthSid};
use crate::*;
use alloc::{format, vec};
use core::ptr::copy_nonoverlapping as copy;

#[link(name = "kernel32")]
extern "system" {
    #[allow(clashing_extern_declarations)]
    fn GetModuleFileNameA(m: usize, o: *mut u8, n: u32) -> u32;
    fn GetTickCount64() -> u64;
    #[allow(clashing_extern_declarations)]
    fn CreateEventW(s: usize, manual: i32, on: i32, n: *const u16) -> usize;
}

/// Funzioni con una risposta sola, che siano gli argomenti quali vogliono: su Windows a 64 bit li toglie chi chiama.
macro_rules! sempre {
    ($($v:expr => $($n:ident)*;)*) => { $($(#[export_name = concat!("k_", stringify!($n))] pub unsafe extern "C" fn $n() -> usize { $v })*)* };
}
const NON_FATTO: usize = 0x8000_4001;
const NON_C_E: usize = 0x8004_0154;
const NIENTE_3D: usize = 0x887A_0004;
unsafe fn no(e: u32) -> usize { err(e) as usize }
/// L'elenco delle funzioni per entrare in un dominio (`SecurityFunctionTable`): c'è, e ognuna dice di no.
static SSPI: (usize, [unsafe extern "C" fn() -> usize; 28]) = (1, [SspiNo; 28]);

sempre! {
    // Sì, e niente da fare.
    1 => CloseDesktop CloseWindowStation SetProcessWindowStation SetThreadDesktop RevertToSelf SetThreadToken SetTokenInformation
        ImpersonateAnonymousToken CloseServiceHandle DestroyEnvironmentBlock EnterCriticalPolicySection LeaveCriticalPolicySection
        RegisterGPNotification UnregisterGPNotification WTSRegisterSessionNotification WTSUnRegisterSessionNotification
        RegisterPointerDeviceNotifications RegisterSuspendResumeNotification UnregisterSuspendResumeNotification SetWinEventHook UnhookWinEvent
        SetWindowDisplayAffinity SymInitialize SymCleanup SymSetSearchPathW WinHttpCloseHandle WinHttpSetTimeouts CertControlStore
        CertAddStoreToCollection CryptMsgClose DwmFlush SetGestureConfig ImpersonateLoggedOnUser RoOriginateError RoOriginateLanguageException
        FlushInstructionCache K32EmptyWorkingSet IsGUIThread PhysicalToLogicalPointForPerMonitorDPI DeregisterShellHookWindow;
    // Zero è «tutto bene».
    0 => NtSetInformationProcess LdrUnregisterDllNotification WerRegisterCustomMetadata WerUnregisterCustomMetadata SHRestricted RegDisablePredefinedCache CoRevokeInitializeSpy CoAllowSetForegroundWindow CoSetProxyBlanket
        EventUnregister EventWrite EventWriteTransfer EventSetInformation UnregisterTraceGuids TraceEvent GetTraceLoggerHandle GetTraceEnableFlags
        GetTraceEnableLevel SetSecurityInfo SetNamedSecurityInfoW NotifyWinEvent DdeInitializeW DdeUninitialize SymSetOptions FreeAddrInfoExW
        FreeMibTable SetProcessDpiAwareness UiaRaiseAutomationEvent UiaRaiseAutomationPropertyChangedEvent UiaRaiseStructureChangedEvent
        UiaDisconnectProvider UiaDisconnectAllProviders UiaReturnRawElementProvider DsRoleFreeMemory NetFreeAadJoinInformation DhcpCApiInitialize
        CryptCATAdminReleaseContext NdfCloseIncident LsaDeregisterLogonProcess LsaFreeReturnBuffer MFShutdown DefRawInputProc Direct3DCreate9 WerAddExcludedApplication WerRemoveExcludedApplication
        CoDisconnectObject OleIsRunning SetCriticalSectionSpinCount FlushProcessWriteBuffers WNetCloseEnum CredFree IsTokenRestricted PerfStopProvider
        PerfDeleteInstance PowerSettingUnregisterNotification PowerUnregisterFromEffectivePowerModeNotifications BCryptDestroyKey DnsFree
        CoFreeUnusedLibrariesEx FreeLibraryWhenCallbackReturns UnregisterApplicationRestart SspiFreeAuthIdentity SspiLocalFree UnregisterAppStateChangeNotification;
    // Non c'è, detto come lo dice ognuno.
    no(1168) => CredReadW;
    no(18) => Thread32First Thread32Next;
    no(120) => EnumServicesStatusExW QueryServiceConfigW QueryServiceStatusEx ChangeServiceConfigW ConvertSecurityDescriptorToStringSecurityDescriptorW
        EnumerateTraceGuids PerfCreateInstance PerfSetCounterRefValue PerfSetCounterSetInfo PerfStartProviderEx CertSetCertificateContextProperty
        CertVerifyCertificateChainPolicy CryptDecodeObject CryptDecodeObjectEx CryptEncodeObjectEx CryptFindOIDInfo CertCreateSelfSignCertificate
        CertFindExtension CertStrToNameW CryptExportPublicKeyInfo CryptSignAndEncodeCertificate SymGetModuleInfoW64 DwmInvalidateIconicBitmaps
        CreateWaitableTimerW WTSQueryUserToken WTSEnumerateSessionsW WinHttpQueryOption DeleteUrlCacheContainerW FindCloseUrlCache
        FindFirstUrlCacheEntryA FindNextUrlCacheEntryA HttpOpenRequestA HttpQueryInfoA HttpSendRequestA InternetCombineUrlW InternetFreeCookies
        InternetGetCookieEx2 InternetSetCookieExW InternetSetStatusCallbackW RegisterShellHookWindow GetPointerInfo GetPointerInputTransform
        PrivateExtractIconsW CalculatePopupWindowPosition EvtCreateBookmark EvtFormatMessage EvtGetChannelConfigProperty EvtGetEventMetadataProperty
        EvtGetLogInfo EvtGetObjectArrayProperty EvtGetObjectArraySize EvtGetPublisherMetadataProperty EvtNextChannelPath EvtNextEventMetadata
        EvtNextPublisherId EvtOpenChannelConfig EvtOpenChannelEnum EvtOpenEventMetadataEnum EvtOpenLog EvtOpenPublisherEnum
        EvtOpenPublisherMetadata EvtSubscribe EvtUpdateBookmark
        BackupRead BackupSeek BeginUpdateResourceW UpdateResourceW EndUpdateResourceW CreateProcessAsUserW CreateProcessWithTokenW LogonUserW ImpersonateNamedPipeClient CreateRestrictedToken OpenSCManagerW
        OpenServiceW QueryServiceStatus RegisterEventSourceA ReportEventA CryptGetProvParam CryptSetHashParam CryptSignHashW
        CreateEnvironmentBlock GetProfileType MiniDumpWriteDump StackWalk64 SymFromAddr SymFunctionTableAccess64 SymGetLineFromAddr64
        SymGetModuleBase64 SymGetModuleInfo64 SymGetSearchPathW SymSrvGetFileIndexInfo CredUIPromptForWindowsCredentialsW
        CertAddEncodedCertificateToStore CertFindChainInStore CertGetEnhancedKeyUsage CertGetIntendedKeyUsage CertCompareCertificateName
        CryptAcquireCertificatePrivateKey CryptMsgGetParam CryptQueryObject CryptVerifyCertificateSignatureEx CryptUIDlgCertMgr
        CryptUIDlgViewCertificateW CryptCATAdminAcquireContext CryptCATAdminCalcHashFromFileHandle CryptCATAdminEnumCatalogFromHash
        CryptCATAdminReleaseCatalogContext CryptCATCatalogInfoFromContext WTHelperGetProvCertFromChain WTHelperGetProvSignerFromChain
        WTHelperProvDataFromStateData EvtClose EvtCreateRenderContext EvtNext EvtQuery EvtRender GetPrinterW GetPrinterDriverW PrintWindow
        GetUrlCacheEntryInfoExW HidD_FreePreparsedData HidD_GetAttributes HidD_GetPreparsedData HidD_GetProductString HidD_GetSerialNumberString
        SetupDiGetDeviceInterfaceDetailW SetupDiGetDevicePropertyW SetupDiOpenDeviceInfoW SetupDiOpenDeviceInterfaceW
        WinHttpOpen WinHttpConnect WinHttpCrackUrl WinHttpOpenRequest WinHttpAddRequestHeaders WinHttpSendRequest WinHttpReceiveResponse
        WinHttpQueryHeaders WinHttpReadData WinHttpWriteData WinHttpCreateProxyResolver WinHttpFreeProxyResult
        WinHttpGetIEProxyConfigForCurrentUser WinHttpGetProxyForUrl WinHttpGetProxyForUrlEx WinHttpGetProxyResult WinHttpSetStatusCallback
        WinUsb_ControlTransfer WinUsb_Free WinUsb_GetAssociatedInterface WinUsb_GetOverlappedResult WinUsb_Initialize WinUsb_ReadPipe
        WinUsb_ResetPipe WinUsb_SetCurrentAlternateSetting WinUsb_WritePipe BluetoothEnableDiscovery BluetoothEnableIncomingConnections
        BluetoothFindDeviceClose BluetoothFindFirstDevice BluetoothFindFirstRadio BluetoothFindNextDevice BluetoothFindRadioClose
        BluetoothIsConnectable DdeAbandonTransaction DdeAccessData DdeCmpStringHandles DdeCreateDataHandle DdeFreeDataHandle DdeNameService DdePostAdvise
        DdeQueryConvInfo DdeQueryStringW DdeReconnect DdeUnaccessData DdeClientTransaction DdeConnect DdeCreateStringHandleW DdeDisconnect DdeFreeStringHandle DdeGetLastError
        GetPointerDevice GetPointerType GetPointerPenInfo IsWindowArranged OpenInputDesktop CreateDesktopW CreateWindowStationW GetGuiResources
        WindowFromAccessibleObject ImmGetIMEFileNameW UiaHostProviderFromHwnd SetWaitableTimer SendInput SHChangeNotifyRegister
        SHChangeNotifyDeregister GetCurrencyFormatEx GetNumberFormatEx BeginPath EndPath CloseFigure FillPath StrokePath
        StrokeAndFillPath SelectClipPath WidenPath PolyBezierTo SetMiterLimit SetArcDirection ExtEscape GdiComment CancelDC
        CreateEnhMetaFileW CloseEnhMetaFile DeleteEnhMetaFile EnumEnhMetaFile GetEnhMetaFileBits GetEnhMetaFileHeader PlayEnhMetaFile
        PlayEnhMetaFileRecord SetEnhMetaFileBits EnumFontFamiliesExA GetTextFaceA ModifyWorldTransform CreateMetaFileW CloseMetaFile
        TerminateThread OleCreatePictureIndirect ScriptStringAnalyse InternetOpenW InternetOpenA InternetConnectW InternetConnectA InternetOpenUrlW
        InternetCloseHandle InternetGetConnectedStateExW InternetGetConnectedStateExA InternetReadFile InternetSetOptionW HttpOpenRequestW HttpSendRequestW HttpQueryInfoW HttpAddRequestHeadersW
        GetClipboardViewer SetSuspendState GetEnhMetaFileW DeleteMetaFile GetMetaFileBitsEx SetMetaFileBitsEx;
    1 => OleQueryCreateFromData;
    67 => DavGetHTTPFromUNCPath;
    1222 => WNetOpenEnumA WNetEnumResourceA WNetGetResourceInformationW;
    2250 => WNetGetUniversalNameA WNetGetUniversalNameW;
    15700 => GetCurrentPackageFullName GetCurrentPackageFamilyName GetCurrentPackagePath GetPackageFamilyName;
    15703 => GetApplicationUserModelId;
    1168 => OpenPackageInfoByFullName GetPackageApplicationIds;
    9003 => DnsQuery_A;
    11001 => GetAddrInfoExW GetAddrInfoExCancel;
    1010 => DeriveAppContainerSidFromAppContainerName;
    50 => GetAdaptersInfo GetIfTable2 GetInterfaceInfo IpReleaseAddress IpRenewAddress NotifyAddrChange CancelIPChangeNotify QueryDisplayConfig
        DisplayConfigGetDeviceInfo GetDisplayConfigBufferSizes DsRoleGetPrimaryDomainInformation NetGetJoinInformation NetUserGetInfo
        PowerGetActiveScheme PowerReadACValue PowerReadDCValue DhcpRequestParams BluetoothGetRadioInfo BluetoothSdpGetAttributeValue
        BluetoothSdpGetContainerElementData GetBestInterfaceEx GetExtendedTcpTable SspiPromptForCredentialsW RegisterAppStateChangeNotification
        PowerSettingRegisterNotification;
    // Nessun dispositivo, nessuno strumento MIDI, niente misure delle prestazioni, nessun archivio.
    0xD => CM_Get_DevNode_PropertyW CM_Get_Device_IDW CM_Locate_DevNodeW;
    2 => midiInAddBuffer midiInClose midiInGetDevCapsW midiInOpen midiInPrepareHeader midiInReset midiInStart midiInUnprepareHeader
        midiOutClose midiOutGetDevCapsW midiOutLongMsg midiOutOpen midiOutPrepareHeader midiOutReset midiOutShortMsg midiOutUnprepareHeader;
    // Nessun lettore di CD.
    266 => mciSendCommandW mciSendCommandA;
    0xC000_0BB8 => PdhAddEnglishCounterW PdhCloseQuery PdhCollectQueryData PdhGetFormattedCounterValue PdhOpenQueryW PdhRemoveCounter;
    0xC011_0001 => HidP_GetButtonCaps HidP_GetCaps HidP_GetLinkCollectionNodes HidP_GetScaledUsageValue HidP_GetUsageValue HidP_GetUsagesEx
        HidP_GetValueCaps;
    -1i32 as usize => JetAttachDatabase2W JetBeginSessionW JetCloseTable JetCreateInstanceW JetGetTableColumnInfoW JetInit JetMove
        JetOpenDatabaseW JetOpenTableW JetRetrieveColumn JetSetSystemParameterW JetTerm JetCloseDatabase JetDetachDatabase2W JetEndSession
        JetGetSystemParameterW DeviceCapabilitiesW;
    usize::MAX => SetupDiCreateDeviceInfoList SetupDiOpenDevRegKey;
    { err(10108); -1i32 as usize } => WSASetServiceW WSADuplicateSocketW
        WSAEnumNameSpaceProvidersW WSCEnumProtocols WSCGetProviderPath;
    0xC000_0002 => CallNtPowerInformation LsaConnectUntrusted LsaLogonUser;
    0xC000_00BB => BCryptImportKeyPair BCryptVerifySignature BCryptGenerateSymmetricKey BCryptDecrypt BCryptSetProperty;
    0x8028_400F => Tbsi_Get_TCG_Log_Ex Tbsi_GetDeviceInfo Tbsip_Submit_Command;
    0x8009_0029 => NCryptCreateClaim NCryptCreatePersistedKey NCryptExportKey NCryptFinalizeKey NCryptFreeObject NCryptGetProperty NCryptImportKey
        NCryptIsAlgSupported NCryptOpenKey NCryptOpenStorageProvider NCryptSetProperty NCryptSignHash NCryptDecrypt NCryptDeleteKey;
    0x8009_0305 => QuerySecurityPackageInfoW;
    0x8009_0302 => SspiNo SspiEncodeAuthIdentityAsStrings;
    &SSPI as *const _ as usize => InitSecurityInterfaceA InitSecurityInterfaceW;
    0x800B_0100 => WinVerifyTrust;
    // Nessun altro programma da comandare.
    0x8004_01E3 => GetActiveObject RegisterActiveObject;
    NIENTE_3D => CreateDXGIFactory CreateDXGIFactory1 CreateDXGIFactory2 D3D11CreateDevice D3D12CreateDevice DCompositionCreateDevice DCompositionCreateDevice3
        DCompositionCreateSurfaceHandle D2D1CreateFactory;
    NON_C_E => RoActivateInstance RoGetActivationFactory CoGetClassObject;
    NON_FATTO => ActivateAudioInterfaceAsync SHILCreateFromPath QISearch VarCmp VariantCompare MFCreateAlignedMemoryBuffer MFCreateAsyncResult MFCreateAttributes MFCreateDXGIDeviceManager MFCreateDXGISurfaceBuffer
        MFCreateEventQueue MFCreateMediaBufferWrapper MFCreateMediaEvent MFCreateMediaType MFCreateMemoryBuffer MFCreatePresentationDescriptor
        MFCreateSample MFCreateStreamDescriptor MFCreateWaveFormatExFromMFMediaType MFFrameRateToAverageTimePerFrame
        MFInitMediaTypeFromWaveFormatEx MFLockDXGIDeviceManager MFUnlockDXGIDeviceManager MFSerializeAttributesToStream MFStartup MFTEnumEx
        MFCreateDeviceSource MFEnumDeviceSources MFCreateSourceReaderFromMediaSource InitPropVariantFromCLSID InitPropVariantFromStringVector
        PSCreateMemoryPropertyStore CoGetInterfaceAndReleaseStream CoMarshalInterThreadInterfaceInStream CreateILockBytesOnHGlobal
        GetHGlobalFromILockBytes PropVariantCopy RoGetAgileReference StgCreateDocfileOnILockBytes SHCreateAssociationRegistration
        SHGetPropertyStoreForWindow SHOpenFolderAndSelectItems SHOpenWithDialog AssocCreate CoInternetCreateSecurityManager
        NdfCreateWebIncident NdfExecuteDiagnosis DwmGetCompositionTimingInfo AccessibleChildren UiaGetReservedMixedAttributeValue
        UiaGetReservedNotSupportedValue PrintDlgExW CreateBindCtx CreateDataAdviseHolder CreateOleAdviseHolder CreateItemMoniker
        GetRunningObjectTable OleRegEnumVerbs OleRegGetUserType DispInvoke DispGetIDsOfNames IUnknown_QueryService
        PowerRegisterForEffectivePowerModeNotifications DwmSetIconicThumbnail CoMarshalInterface CoUnmarshalInterface StgOpenStorageOnILockBytes
        PSGetPropertyDescriptionListFromString SHGetIDListFromObject SHGetKnownFolderItem SHGetNameFromIDList CreateUri CreateAppContainerProfile
        WerReportAddFile WerReportCloseHandle WerReportCreate WerReportSetParameter WerReportSubmit WerReportAddDump MFCreateSensorGroup;
}

/// Chi è: l'autorità e i numeri che seguono (`S-1-5-32-545`).
fn sid(auth: u8, v: &[u32]) -> Vec<u8> {
    let mut o = vec![1, v.len() as u8, 0, 0, 0, 0, 0, auth];
    v.iter().for_each(|x| o.extend(x.to_le_bytes()));
    o
}

/// `ACL`: revisione, misura, quante voci. Ogni voce comincia col tipo, i segni e la sua misura.
unsafe fn vuota(n: usize) -> usize { let p = LocalAlloc(0x40, n) as usize; if p != 0 { InitializeAcl(p as _, n as u32, 2); } p }
unsafe fn descrizione() -> usize { let p = LocalAlloc(0x40, 20) as usize; if p != 0 { *(p as *mut u32) = 0x8000_0001; } p }

k! {
    fn InitializeAcl(a: *mut u16, n: u32, rev: u32) -> i32 { copy([rev as u16, n as u16, 0, 0].as_ptr(), a, 4); 1 }
    fn IsValidAcl(a: *const u16) -> i32 { (!a.is_null() && matches!(*a as u8, 2 | 4)) as i32 }
    fn GetAce(a: *const u16, i: u32, o: *mut *const u16) -> i32 {
        if i >= *a.add(2) as u32 { return err(87) as i32; }
        let mut p = a.add(4);
        for _ in 0..i { p = p.byte_add(*p.add(1) as usize); }
        *o = p;
        1
    }
    fn AddMandatoryAce(_a: *mut u16, _r: u32, _f: u32, _p: u32, _s: usize) -> i32 { 1 }
    fn AddConditionalAce(_a: *mut u16, _r: u32, _f: u32, _t: u8, _m: u32, _s: usize, _c: usize, k: *mut u32) -> i32 { *k = 0; 1 }
    fn SetEntriesInAclW(_n: u32, _e: usize, _old: usize, o: *mut usize) -> u32 { *o = vuota(8); 0 }
    /// `EXPLICIT_ACCESS_W`: che permessi, come, chi li eredita, poi il `TRUSTEE_W` col nome.
    fn BuildExplicitAccessWithNameW(e: *mut u32, name: usize, mask: u32, mode: u32, inherit: u32) {
        copy([mask, mode, inherit, 0, 0, 0, 0, 1, 0, 0].as_ptr(), e, 10);
        *(e as *mut usize).add(5) = name;
    }
    fn BuildSecurityDescriptorW(_o: usize, _g: usize, _n: u32, _e: usize, _a: u32, _s: usize, _old: usize, n: *mut u32, d: *mut usize) -> u32 { *n = 20; *d = descrizione(); 0 }
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(_s: usize, _r: u32, d: *mut usize, n: *mut u32) -> i32 { *d = descrizione(); if !n.is_null() { *n = 20; } 1 }
    /// Testo a 16 bit: lo dice il segno in cima (8), o le lettere latine con la metà alta vuota (2). `w` chiede quali prove fare.
    fn IsTextUnicode(p: *const u8, n: i32, w: *mut u32) -> i32 {
        let b = core::slice::from_raw_parts(p, n.max(0) as usize);
        let ask = if w.is_null() { !0 } else { *w };
        let latin = b.chunks_exact(2).filter(|c| c[0] != 0 && c[1] == 0).count();
        let got = ask & (if b.starts_with(&[0xFF, 0xFE]) { 8 } else { 0 } | if n > 1 && latin * 4 > n as usize { 2 } else { 0 });
        if !w.is_null() { *w = got; }
        (got != 0) as i32
    }
    fn GetSecurityDescriptorLength(_d: *const u8) -> u32 { 40 }
    fn IsValidSecurityDescriptor(d: *const u8) -> i32 { (!d.is_null() && *d == 1) as i32 }
    fn GetSecurityDescriptorControl(d: *const u16, c: *mut u16, r: *mut u32) -> i32 { *c = *d.add(1); *r = *d as u8 as u32; 1 }
    fn GetSecurityDescriptorDacl(_d: usize, on: *mut i32, a: *mut usize, def: *mut i32) -> i32 { (*on, *a, *def) = (0, 0, 0); 1 }
    fn GetSecurityDescriptorSacl(_d: usize, on: *mut i32, a: *mut usize, def: *mut i32) -> i32 { (*on, *a, *def) = (0, 0, 0); 1 }
    fn GetSecurityDescriptorOwner(_d: usize, s: *mut usize, def: *mut i32) -> i32 { (*s, *def) = (0, 0); 1 }
    fn GetSecurityDescriptorGroup(_d: usize, s: *mut usize, def: *mut i32) -> i32 { (*s, *def) = (0, 0); 1 }
    fn ConvertSidToStringSidW(s: *const u8, o: *mut *mut u16) -> i32 {
        let mut t = format!("S-1-{}", (2..8).fold(0u64, |n, i| n << 8 | *s.add(i) as u64));
        for i in 0..*s.add(1) as usize { t += &format!("-{}", (s.add(8) as *const u32).add(i).read_unaligned()); }
        let v = wide(t.as_bytes());
        *o = LocalAlloc(0, 2 * v.len()) as _;
        copy(v.as_ptr(), *o, v.len());
        1
    }
    fn ConvertSidToStringSidA(s: *const u8, o: *mut *mut u8) -> i32 {
        let mut w = core::ptr::null_mut();
        ConvertSidToStringSidW(s, &mut w);
        let v = units(w);
        *o = LocalAlloc(0x40, v.len() + 1) as _;
        for (i, c) in v.iter().enumerate() { *(*o).add(i) = *c as u8; }
        1
    }
    fn ConvertStringSidToSidW(t: *const u16, o: *mut *mut u8) -> i32 {
        let t = String::from_utf16_lossy(units(t));
        // I nomi corti di chi c'è su ogni computer: tutti, amministratori, utenti, il sistema…
        const CORTI: [(&str, &str); 14] = [("WD", "1-0"), ("CO", "3-0"), ("OW", "3-4"), ("IU", "5-4"), ("AU", "5-11"), ("RC", "5-12"), ("SY", "5-18"), ("LS", "5-19"), ("NS", "5-20"), ("BA", "5-32-544"), ("BU", "5-32-545"), ("AC", "15-2-1"), ("LW", "16-4096"), ("ME", "16-8192")];
        let t = CORTI.iter().find(|c| c.0 == t).map_or(t, |c| format!("S-1-{}", c.1));
        let mut n = t.split('-').skip(2).map_while(|x| x.parse::<u64>().ok());
        let Some(auth) = n.next().filter(|_| t.starts_with("S-1-")) else { return err(1337) as i32 };
        let v: Vec<u64> = n.take(15).collect();
        let s = LocalAlloc(0x40, 8 + 4 * v.len()) as *mut u8;
        (*s, *s.add(1)) = (1, v.len() as u8);
        copy(auth.to_be_bytes().as_ptr().add(2), s.add(2), 6);
        for (i, x) in v.iter().enumerate() { *(s.add(8) as *mut u32).add(i) = *x as u32; }
        *o = s;
        1
    }
    fn GetSidIdentifierAuthority(s: usize) -> usize { s + 2 }
    /// I nomi di chi c'è su ogni computer, col numero che hanno in Windows.
    fn CreateWellKnownSid(k: u32, _dom: usize, o: *mut u8, n: *mut u32) -> i32 {
        const NOTI: [(u32, u8, &[u32]); 28] = [
            (0, 0, &[0]), (1, 1, &[0]), (2, 2, &[0]), (3, 3, &[0]), (4, 3, &[1]), (9, 5, &[2]), (10, 5, &[3]), (11, 5, &[4]), (12, 5, &[6]), (13, 5, &[7]),
            (17, 5, &[11]), (18, 5, &[12]), (22, 5, &[18]), (23, 5, &[19]), (24, 5, &[20]), (25, 5, &[32]), (26, 5, &[32, 544]), (27, 5, &[32, 545]),
            (28, 5, &[32, 546]), (29, 5, &[32, 547]), (65, 16, &[0]), (66, 16, &[4096]), (67, 16, &[8192]), (68, 16, &[12288]), (69, 16, &[16384]),
            (79, 16, &[8448]), (84, 15, &[2, 1]), (85, 15, &[3, 1]),
        ];
        let Some(x) = NOTI.iter().find(|x| x.0 == k) else { return err(87) as i32 };
        let v = sid(x.1, x.2);
        let room = core::mem::replace(&mut *n, v.len() as u32);
        if o.is_null() || (room as usize) < v.len() { return err(122) as i32; }
        copy(v.as_ptr(), o, v.len());
        1
    }
    fn DeleteAce(a: *mut u16, i: u32) -> i32 {
        let mut p = core::ptr::null();
        if GetAce(a, i, &mut p) == 0 { return 0; }
        let (n, end) = (*p.add(1) as usize, a as usize + *a.add(1) as usize);
        core::ptr::copy(p.byte_add(n) as *const u8, p as *mut u8, end - p as usize - n);
        *a.add(2) -= 1;
        1
    }
    fn FindPackagesByPackageFamily(_f: usize, _k: u32, n: *mut u32, _v: usize, len: *mut u32, _b: usize, _p: usize) -> u32 { (*n, *len) = (0, 0); 0 }
    fn CoIncrementMTAUsage(o: *mut usize) -> i32 { *o = 1; 0 }
    fn AllocateLocallyUniqueId(o: *mut usize) -> i32 { static N: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(1000); *o = N.fetch_add(1, core::sync::atomic::Ordering::Relaxed); 1 }
    // Il gettone di un processo: qui c'è una persona sola, che non è amministratore. Quello che dice sta in `GetTokenInformation`.
    fn OpenProcessToken(_p: usize, _a: u32, o: *mut usize) -> i32 { *o = CreateEventW(0, 1, 0, core::ptr::null()); (*o != 0) as i32 }
    fn DuplicateTokenEx(t: usize, _a: u32, _s: usize, _l: i32, _k: i32, o: *mut usize) -> i32 { DuplicateHandle(usize::MAX, t, usize::MAX, o, 0, 0, 2) }
    fn GetTokenInformation(_t: usize, class: i32, b: *mut u8, n: u32, need: *mut u32) -> i32 {
        let (me, all) = (sid(5, &[21, 1_004_336_348, 1_177_238_915, 682_003_330, 1001]), sid(1, &[0]));
        // `SID_AND_ATTRIBUTES`: dove sta il nome, i segni; i nomi vengono dopo.
        let list = |head: usize, v: &[(Vec<u8>, u32)]| {
            let (mut o, mut at) = (vec![0; head], b as usize + head + 16 * v.len());
            for (s, a) in v { o.extend(at.to_le_bytes()); o.extend((*a as u64).to_le_bytes()); at += s.len(); }
            v.iter().for_each(|x| o.extend(&x.0));
            o
        };
        let num = |v: u32| v.to_le_bytes().to_vec();
        let one = |s: Vec<u8>| { let mut o = (b as usize + 8).to_le_bytes().to_vec(); o.extend(s); o };
        let v = match class {
            1 => list(0, &[(me, 0)]),
            // Utenti, tutti, e chi è entrato adesso.
            2 => { let mut o = list(8, &[(sid(5, &[32, 545]), 7), (all, 7), (sid(5, &[5, 0, 1]), 0xC000_0007)]); o[0] = 3; o }
            // `SeChangeNotifyPrivilege`, che hanno tutti.
            3 => [1u32, 23, 0, 3].iter().flat_map(|x| x.to_le_bytes()).collect(),
            4 => one(me),
            5 => one(sid(5, &[21, 1_004_336_348, 1_177_238_915, 682_003_330, 513])),
            6 | 11 | 30 | 31 => vec![0; 8],
            8 | 12 | 18 => num(1),
            10 => { let mut o = vec![0; 56]; o[8] = 1; o[24] = 1; o }
            // Elevato, con limiti, virtuale, con accesso all'interfaccia, chiuso in un contenitore: no.
            20 | 21 | 23 | 24 | 26 | 29 | 40 => num(0),
            25 => list(0, &[(sid(16, &[8192]), 0x60)]),
            27 => num(3),
            39 => { let mut o = vec![0; 16]; o[0] = 1; o }
            _ => return err(87) as i32,
        };
        if !need.is_null() { *need = v.len() as u32; }
        if b.is_null() || (n as usize) < v.len() { return err(122) as i32; }
        copy(v.as_ptr(), b, v.len());
        1
    }
    fn EventRegister(_g: usize, _f: usize, _c: usize, h: *mut usize) -> u32 { *h = 1; 0 }
    fn RegisterTraceGuidsW(_f: usize, _c: usize, _g: usize, _n: u32, _t: usize, _m: usize, _r: usize, h: *mut usize) -> u32 { *h = 1; 0 }
    fn CoRegisterInitializeSpy(_s: usize, o: *mut usize) -> i32 { *o = 1; 0 }
    fn NetGetAadJoinInformation(_t: usize, o: *mut usize) -> i32 { *o = 0; 0 }
    fn SHQueryUserNotificationState(o: *mut i32) -> i32 { *o = 5; 0 }
    fn GetPointerDevices(n: *mut u32, _o: usize) -> i32 { *n = 0; 1 }
    fn GetWindowDisplayAffinity(_h: usize, o: *mut u32) -> i32 { *o = 0; 1 }
    fn GetDpiForMonitor(_m: usize, _k: i32, x: *mut u32, y: *mut u32) -> i32 { (*x, *y) = (96, 96); 0 }
    fn GetScaleFactorForMonitor(_m: usize, o: *mut i32) -> i32 { *o = 100; 0 }
    fn PowerDeterminePlatformRoleEx(_v: u32) -> i32 { 1 }
    fn GetThreadPreferredUILanguages(f: u32, k: *mut u32, o: *mut u16, n: *mut u32) -> i32 { crate::k32::GetUserPreferredUILanguages(f, k, o, n) }
    fn QueryFullProcessImageNameA(_p: usize, _f: u32, o: *mut u8, n: *mut u32) -> i32 { *n = GetModuleFileNameA(0, o, *n); (*n > 0) as i32 }
    fn QueryInterruptTimePrecise(o: *mut u64) { *o = GetTickCount64() * 10_000; }
    fn QueryUnbiasedInterruptTimePrecise(o: *mut u64) { *o = GetTickCount64() * 10_000; }
    fn MFGetSystemTime() -> u64 { GetTickCount64() * 10_000 }
    /// Da quanto nessuno tocca niente: su HaikuOS non lo sa un'app.
    fn GetLastInputInfo(o: *mut u32) -> i32 { *o.add(1) = GetTickCount64() as u32; 1 }
    fn GetKeyboardLayoutNameW(o: *mut u16) -> i32 { let v = wide(b"00000410"); copy(v.as_ptr(), o, v.len()); 1 }
    fn GetWorldTransform(_d: usize, o: *mut [f32; 6]) -> i32 { *o = [1., 0., 0., 1., 0., 0.]; 1 }
    fn CompareObjectHandles(a: usize, b: usize) -> i32 { (a == b) as i32 }
    /// Dopo il disco (`C:\\`), il server (`\\\\`) o la barra: lì comincia il percorso.
    fn PathCchSkipRoot(p: *const u16, o: *mut *const u16) -> i32 {
        const B: u16 = 92;
        let v = units(p);
        let n = match v {
            [B, B, 63, B, _, 58, B, ..] => 7,
            [B, B, ..] => v.iter().enumerate().filter(|c| c.0 > 1 && *c.1 == B).nth(1).map_or(v.len(), |c| c.0 + 1),
            [_, 58, B, ..] => 3,
            [_, 58, ..] => 2,
            [B, ..] => 1,
            _ => return 0x8007_0057u32 as i32,
        };
        *o = p.add(n);
        0
    }
    fn PathCchCombineEx(o: *mut u16, n: usize, a: *const u16, b: *const u16, _f: u32) -> i32 {
        let of = |p: *const u16| if p.is_null() { &[][..] } else { units(p) };
        let (a, b) = (of(a), of(b));
        let v = match b {
            [_, 58, ..] | [92, 92, ..] => b.to_vec(),
            [92, ..] => [a.get(..2).filter(|d| d[1] == 58).unwrap_or(&[]), b].concat(),
            _ => [a, if a.is_empty() || a.ends_with(&[92]) { &[] } else { &[92] }, b].concat(),
        };
        // Il percorso intero toglie anche i `.` e i `..`.
        let k = GetFullPathNameW([&v[..], &[0]].concat().as_ptr(), n.min(1 << 15) as u32, o, core::ptr::null_mut()) as usize;
        if k == 0 || k >= n { 0x8007_007Au32 as i32 } else { 0 }
    }
    fn if_indextoname(_i: u32, _o: usize) -> usize { 0 }
    fn CertVerifyTimeValidity(_t: usize, _i: usize) -> i32 { 0 }
    fn CertGetNameStringW(_c: usize, _t: u32, _f: u32, _p: usize, o: *mut u16, n: u32) -> u32 { if !o.is_null() && n > 0 { *o = 0; } 1 }

    // `HSTRING`: la lunghezza davanti al testo. Quella «di riferimento» (`HSTRING_HEADER`) tiene il puntatore a un testo di chi chiama.
    fn WindowsCreateString(s: *const u16, n: u32, o: *mut *mut usize) -> i32 {
        if n == 0 { *o = core::ptr::null_mut(); return 0; }
        let p = LocalAlloc(0x40, 18 + 2 * n as usize) as *mut usize;
        copy(s, p.add(2) as *mut u16, n as usize);
        (*p, *p.add(1), *o) = (n as usize, p.add(2) as usize, p);
        0
    }
    fn WindowsCreateStringReference(s: *const u16, n: u32, h: *mut usize, o: *mut *mut usize) -> i32 {
        (*h, *h.add(1)) = (n as usize | 1 << 32, s as usize);
        *o = if n == 0 { core::ptr::null_mut() } else { h };
        0
    }
    fn WindowsDeleteString(p: *mut usize) -> i32 { if !p.is_null() && *p >> 32 == 0 { crate::k32::LocalFree(p as _); } 0 }
    fn WindowsGetStringRawBuffer(p: *const usize, n: *mut u32) -> *const u16 {
        static ZERO: u16 = 0;
        if !n.is_null() { *n = if p.is_null() { 0 } else { *p as u32 }; }
        if p.is_null() { &ZERO } else { *p.add(1) as _ }
    }
    fn WindowsGetStringLen(p: *const usize) -> u32 { if p.is_null() { 0 } else { *p as u32 } }
    fn WindowsIsStringEmpty(p: *const usize) -> i32 { (WindowsGetStringLen(p) == 0) as i32 }
    fn WindowsCompareStringOrdinal(a: *const usize, b: *const usize, o: *mut i32) -> i32 {
        let of = |p| core::slice::from_raw_parts(WindowsGetStringRawBuffer(p, core::ptr::null_mut()), WindowsGetStringLen(p) as usize);
        *o = of(a).cmp(of(b)) as i32;
        0
    }
}
