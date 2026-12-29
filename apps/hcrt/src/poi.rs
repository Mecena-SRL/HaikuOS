//! Quello che HaikuOS non ha, o non ancora, ma che un programma grande chiede lo stesso: lettori d'impronte, criteri di dominio, schede 3D,
//! stampanti… Risponde «non c'è», e il programma va avanti senza. Più i permessi (`ACL`), che nella sandbox non decidono niente:
//! le strutture sono quelle vere, chi le guarda le trova in ordine.
use crate::k32::{err, LocalAlloc};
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
    fn GetTimeZoneInformation(o: *mut u16) -> u32;
}

/// Funzioni con una risposta sola, quali che siano gli argomenti. Accanto al nome c'è quanti sono: a 32 bit li toglie chi è chiamato.
#[cfg(target_arch = "x86_64")]
macro_rules! sempre {
    ($($v:expr => $($n:ident $k:literal),*;)*) => { $($(#[export_name = concat!("k_", stringify!($n))] pub unsafe extern "system" fn $n() -> usize { $v })*)* };
}
#[cfg(target_arch = "x86")]
macro_rules! sempre {
    ($($v:expr => $($n:ident $k:literal),*;)*) => { $($(const _: () = {
        unsafe extern "C" fn si() -> usize { $v }
        #[unsafe(naked)]
        #[export_name = concat!("k_", stringify!($n))]
        unsafe extern "C" fn $n() { core::arch::naked_asm!("call {}", "ret {}", sym si, const 4 * $k) }
    };)*)* };
}
const NON_FATTO: usize = 0x8000_4001;
const NON_C_E: usize = 0x8004_0154;
const NIENTE_3D: usize = 0x887A_0004;
unsafe fn no(e: u32) -> usize { err(e) as usize }
/// L'elenco delle funzioni per entrare in un dominio (`SecurityFunctionTable`): c'è, e ognuna dice di no.
#[cfg(target_arch = "x86_64")]
static SSPI: (usize, [unsafe extern "system" fn() -> usize; 28]) = { unsafe extern "system" fn no() -> usize { 0x8009_0302 } (1, [no; 28]) };
#[cfg(target_arch = "x86")]
static SSPI: (usize, [unsafe extern "C" fn(); 28]) = {
    #[unsafe(naked)]
    unsafe extern "C" fn no<const N: usize>() { core::arch::naked_asm!("mov eax, 0x80090302", "ret {}", const 4 * N) }
    (1, [no::<2>, no::<3>, no::<9>, no::<1>, no::<0>, no::<12>, no::<9>, no::<2>, no::<1>, no::<2>, no::<3>, no::<1>, no::<1>, no::<4>, no::<4>, no::<1>, no::<2>, no::<0>, no::<0>, no::<4>, no::<4>, no::<8>, no::<0>, no::<2>, no::<4>, no::<4>, no::<4>, no::<0>])
};

sempre! {
    // Sì, e niente da fare.
    1 => CloseDesktop 1, CloseWindowStation 1, SetProcessWindowStation 1, SetThreadDesktop 1, RevertToSelf 0, SetThreadToken 2, SetTokenInformation 4,
        ImpersonateAnonymousToken 1, CloseServiceHandle 1, DestroyEnvironmentBlock 1, EnterCriticalPolicySection 1, LeaveCriticalPolicySection 1,
        RegisterGPNotification 2, UnregisterGPNotification 1, WTSRegisterSessionNotification 2, WTSUnRegisterSessionNotification 1,
        RegisterPointerDeviceNotifications 2, RegisterSuspendResumeNotification 2, UnregisterSuspendResumeNotification 1, SetWinEventHook 7,
        UnhookWinEvent 1, SetWindowDisplayAffinity 2, SymInitialize 3, SymCleanup 1, SymSetSearchPathW 2, WinHttpCloseHandle 1, WinHttpSetTimeouts 5,
        CertControlStore 4, CertAddStoreToCollection 4, CryptMsgClose 1, DwmFlush 0, SetGestureConfig 5, ImpersonateLoggedOnUser 1,
        RoOriginateError 2, RoOriginateLanguageException 3, FlushInstructionCache 3, K32EmptyWorkingSet 1, IsGUIThread 1,
        PhysicalToLogicalPointForPerMonitorDPI 2, DeregisterShellHookWindow 1;
    // Zero è «tutto bene».
    0 => NtSetInformationProcess 4, LdrUnregisterDllNotification 1, WerRegisterCustomMetadata 2, WerUnregisterCustomMetadata 1, SHRestricted 1,
        RegDisablePredefinedCache 0, CoRevokeInitializeSpy 2, CoAllowSetForegroundWindow 2, CoSetProxyBlanket 8, EventUnregister 2, EventWrite 5,
        EventWriteTransfer 7, EventSetInformation 5, UnregisterTraceGuids 2, TraceEvent 3, GetTraceLoggerHandle 1, GetTraceEnableFlags 2,
        GetTraceEnableLevel 2, SetSecurityInfo 7, SetNamedSecurityInfoW 7, NotifyWinEvent 4, DdeInitializeW 4, DdeUninitialize 1, SymSetOptions 1,
        FreeAddrInfoExW 1, FreeMibTable 1, SetProcessDpiAwareness 1, UiaRaiseAutomationEvent 2, UiaRaiseAutomationPropertyChangedEvent 10,
        UiaRaiseStructureChangedEvent 4, UiaDisconnectProvider 1, UiaDisconnectAllProviders 0, UiaReturnRawElementProvider 4, DsRoleFreeMemory 1,
        NetFreeAadJoinInformation 1, DhcpCApiInitialize 1, CryptCATAdminReleaseContext 2, NdfCloseIncident 1, LsaDeregisterLogonProcess 1,
        LsaFreeReturnBuffer 1, MFShutdown 0, DefRawInputProc 3, Direct3DCreate9 1, WerAddExcludedApplication 2, WerRemoveExcludedApplication 2,
        CoDisconnectObject 2, OleIsRunning 1, SetCriticalSectionSpinCount 2, FlushProcessWriteBuffers 0, WNetCloseEnum 1, CredFree 1,
        IsTokenRestricted 1, PerfStopProvider 1, PerfDeleteInstance 2, PowerSettingUnregisterNotification 1,
        PowerUnregisterFromEffectivePowerModeNotifications 1, BCryptDestroyKey 1, DnsFree 2, CoFreeUnusedLibrariesEx 2,
        FreeLibraryWhenCallbackReturns 2, UnregisterApplicationRestart 0, SspiFreeAuthIdentity 1, SspiLocalFree 1,
        UnregisterAppStateChangeNotification 1;
    // Non c'è, detto come lo dice ognuno.
    no(1168) => CredReadW 4;
    no(18) => Thread32First 2, Thread32Next 2;
    no(120) => EnumServicesStatusExW 10, QueryServiceConfigW 4, QueryServiceStatusEx 5, ChangeServiceConfigW 11,
        ConvertSecurityDescriptorToStringSecurityDescriptorW 5, EnumerateTraceGuids 3, PerfCreateInstance 4, PerfSetCounterRefValue 4,
        PerfSetCounterSetInfo 3, PerfStartProviderEx 3, CertSetCertificateContextProperty 4, CertVerifyCertificateChainPolicy 4, CryptDecodeObject 7,
        CryptDecodeObjectEx 8, CryptEncodeObjectEx 7, CryptFindOIDInfo 3, CertCreateSelfSignCertificate 8, CertFindExtension 3, CertStrToNameW 7,
        CryptExportPublicKeyInfo 5, CryptSignAndEncodeCertificate 9, SymGetModuleInfoW64 4, DwmInvalidateIconicBitmaps 1,
        WTSQueryUserToken 2, WTSEnumerateSessionsW 5, WinHttpQueryOption 4, DeleteUrlCacheContainerW 2, FindCloseUrlCache 1,
        FindFirstUrlCacheEntryA 3, FindNextUrlCacheEntryA 3, HttpOpenRequestA 8, HttpQueryInfoA 5, HttpSendRequestA 5, InternetCombineUrlW 5,
        InternetFreeCookies 2, InternetGetCookieEx2 5, InternetSetCookieExW 5, InternetSetStatusCallbackW 2, RegisterShellHookWindow 1,
        GetPointerInfo 2, GetPointerInputTransform 3, PrivateExtractIconsW 8, CalculatePopupWindowPosition 5, EvtCreateBookmark 1, EvtFormatMessage 9,
        EvtGetChannelConfigProperty 6, EvtGetEventMetadataProperty 6, EvtGetLogInfo 5, EvtGetObjectArrayProperty 7, EvtGetObjectArraySize 2,
        EvtGetPublisherMetadataProperty 6, EvtNextChannelPath 4, EvtNextEventMetadata 2, EvtNextPublisherId 4, EvtOpenChannelConfig 3,
        EvtOpenChannelEnum 2, EvtOpenEventMetadataEnum 2, EvtOpenLog 3, EvtOpenPublisherEnum 2, EvtOpenPublisherMetadata 5, EvtSubscribe 8,
        EvtUpdateBookmark 2, BackupRead 7, BackupSeek 6, BeginUpdateResourceW 2, UpdateResourceW 6, EndUpdateResourceW 2, CreateProcessAsUserW 11,
        CreateProcessWithTokenW 9, LogonUserW 6, ImpersonateNamedPipeClient 1, CreateRestrictedToken 9,
        QueryServiceStatus 2, RegisterEventSourceA 2, ReportEventA 9, CryptGetProvParam 5, CryptSetHashParam 4, CryptSignHashW 6,
        CreateEnvironmentBlock 3, GetProfileType 1, MiniDumpWriteDump 7, StackWalk64 9, SymFromAddr 5, SymFunctionTableAccess64 3,
        SymGetLineFromAddr64 5, SymGetModuleBase64 3, SymGetModuleInfo64 4, SymGetSearchPathW 3, SymSrvGetFileIndexInfo 3,
        CredUIPromptForWindowsCredentialsW 9, CertAddEncodedCertificateToStore 6, CertFindChainInStore 6, CertGetEnhancedKeyUsage 4,
        CertGetIntendedKeyUsage 4, CertCompareCertificateName 3, CryptAcquireCertificatePrivateKey 6, CryptMsgGetParam 5, CryptQueryObject 11,
        CryptVerifyCertificateSignatureEx 8, CryptUIDlgCertMgr 1, CryptUIDlgViewCertificateW 2, CryptCATAdminAcquireContext 3,
        CryptCATAdminCalcHashFromFileHandle 4, CryptCATAdminEnumCatalogFromHash 5, CryptCATAdminReleaseCatalogContext 3,
        CryptCATCatalogInfoFromContext 3, WTHelperGetProvCertFromChain 2, WTHelperGetProvSignerFromChain 4, WTHelperProvDataFromStateData 1,
        EvtClose 1, EvtCreateRenderContext 3, EvtNext 6, EvtQuery 4, EvtRender 7, PrintWindow 3, GetUrlCacheEntryInfoExW 7, HidD_FreePreparsedData 1,
        HidD_GetAttributes 2, HidD_GetPreparsedData 2, HidD_GetProductString 3, HidD_GetSerialNumberString 3, SetupDiGetDeviceInterfaceDetailW 6,
        SetupDiGetDevicePropertyW 8, SetupDiOpenDeviceInfoW 5, SetupDiOpenDeviceInterfaceW 4, WinHttpOpen 5, WinHttpConnect 4, WinHttpCrackUrl 4,
        WinHttpOpenRequest 7, WinHttpAddRequestHeaders 4, WinHttpSendRequest 7, WinHttpReceiveResponse 2, WinHttpQueryHeaders 6, WinHttpReadData 4,
        WinHttpWriteData 4, WinHttpCreateProxyResolver 2, WinHttpFreeProxyResult 1, WinHttpGetIEProxyConfigForCurrentUser 1, WinHttpGetProxyForUrl 4,
        WinHttpGetProxyForUrlEx 4, WinHttpGetProxyResult 2, WinHttpSetStatusCallback 4, WinUsb_ControlTransfer 7, WinUsb_Free 1,
        WinUsb_GetAssociatedInterface 3, WinUsb_GetOverlappedResult 4, WinUsb_Initialize 2, WinUsb_ReadPipe 6, WinUsb_ResetPipe 2,
        WinUsb_SetCurrentAlternateSetting 2, WinUsb_WritePipe 6, BluetoothEnableDiscovery 2, BluetoothEnableIncomingConnections 2,
        BluetoothFindDeviceClose 1, BluetoothFindFirstDevice 2, BluetoothFindFirstRadio 2, BluetoothFindNextDevice 2, BluetoothFindRadioClose 1,
        BluetoothIsConnectable 1, DdeAbandonTransaction 3, DdeAccessData 2, DdeCmpStringHandles 2, DdeCreateDataHandle 7, DdeFreeDataHandle 1,
        DdeNameService 4, DdePostAdvise 3, DdeQueryConvInfo 3, DdeQueryStringW 5, DdeReconnect 1, DdeUnaccessData 1, DdeClientTransaction 8,
        DdeConnect 4, DdeCreateStringHandleW 3, DdeDisconnect 1, DdeFreeStringHandle 2, DdeGetLastError 1, GetPointerDevice 2, GetPointerType 2,
        GetPointerPenInfo 2, IsWindowArranged 1, OpenInputDesktop 3, CreateDesktopW 6, CreateWindowStationW 4, GetGuiResources 2,
        WindowFromAccessibleObject 2, ImmGetIMEFileNameW 3, UiaHostProviderFromHwnd 2, SendInput 3, SHChangeNotifyRegister 6,
        SHChangeNotifyDeregister 1, GetCurrencyFormatEx 6, GetNumberFormatEx 6, 
         SetMiterLimit 3, SetArcDirection 2, GdiComment 3, CancelDC 1,
        CreateEnhMetaFileW 4, CloseEnhMetaFile 1, DeleteEnhMetaFile 1, EnumEnhMetaFile 5, GetEnhMetaFileBits 3, GetEnhMetaFileHeader 3,
        PlayEnhMetaFile 3, PlayEnhMetaFileRecord 4, SetEnhMetaFileBits 2, ModifyWorldTransform 3,
        CreateMetaFileW 1, CloseMetaFile 1, TerminateThread 2, OleCreatePictureIndirect 4, ScriptStringAnalyse 13, InternetOpenW 5, InternetOpenA 5,
        InternetConnectW 8, InternetConnectA 8, InternetOpenUrlW 6, InternetCloseHandle 1, InternetGetConnectedStateExW 4,
        InternetGetConnectedStateExA 4, InternetReadFile 4, InternetSetOptionW 4, HttpOpenRequestW 8, HttpSendRequestW 5, HttpQueryInfoW 5,
        HttpAddRequestHeadersW 4, GetClipboardViewer 0, SetSuspendState 3, GetEnhMetaFileW 1, DeleteMetaFile 1, GetMetaFileBitsEx 3,
        SetMetaFileBitsEx 2;
    1 => OleQueryCreateFromData 1;
    67 => DavGetHTTPFromUNCPath 3;
    1222 => WNetOpenEnumA 5, WNetEnumResourceA 4, WNetGetResourceInformationW 4;
    2250 => WNetGetUniversalNameA 4, WNetGetUniversalNameW 4;
    15700 => GetCurrentPackageFullName 2, GetCurrentPackageFamilyName 2, GetCurrentPackagePath 2, GetPackageFamilyName 3;
    15703 => GetApplicationUserModelId 3;
    1168 => OpenPackageInfoByFullName 3, GetPackageApplicationIds 4;
    9003 => DnsQuery_A 6;
    11001 => GetAddrInfoExW 10, GetAddrInfoExCancel 1;
    1010 => DeriveAppContainerSidFromAppContainerName 2;
    50 => GetAdaptersInfo 2, GetIfTable2 1, GetInterfaceInfo 2, IpReleaseAddress 1, IpRenewAddress 1, NotifyAddrChange 2, CancelIPChangeNotify 1,
        QueryDisplayConfig 6, DisplayConfigGetDeviceInfo 1, GetDisplayConfigBufferSizes 3, DsRoleGetPrimaryDomainInformation 3,
        NetGetJoinInformation 3, NetUserGetInfo 4, PowerGetActiveScheme 2, PowerReadACValue 7, PowerReadDCValue 7, DhcpRequestParams 11,
        BluetoothGetRadioInfo 2, BluetoothSdpGetAttributeValue 4, BluetoothSdpGetContainerElementData 4, GetBestInterfaceEx 2, GetExtendedTcpTable 6,
        SspiPromptForCredentialsW 8, RegisterAppStateChangeNotification 3, PowerSettingRegisterNotification 4;
    // Nessun dispositivo, nessuno strumento MIDI, niente misure delle prestazioni, nessun archivio.
    0xD => CM_Get_DevNode_PropertyW 6, CM_Get_Device_IDW 4, CM_Locate_DevNodeW 3;
    2 => midiInAddBuffer 3, midiInClose 1, midiInGetDevCapsW 3, midiInOpen 5, midiInPrepareHeader 3, midiInReset 1, midiInStart 1,
        midiInUnprepareHeader 3, midiOutClose 1, midiOutGetDevCapsW 3, midiOutLongMsg 3, midiOutOpen 5, midiOutPrepareHeader 3, midiOutReset 1,
        midiOutShortMsg 2, midiOutUnprepareHeader 3;
    // Nessun lettore di CD.
    266 => mciSendCommandW 4, mciSendCommandA 4;
    0xC000_0BB8 => PdhAddEnglishCounterW 4, PdhCloseQuery 1, PdhCollectQueryData 1, PdhGetFormattedCounterValue 4, PdhOpenQueryW 3,
        PdhRemoveCounter 1;
    0xC011_0001 => HidP_GetButtonCaps 4, HidP_GetCaps 2, HidP_GetLinkCollectionNodes 3, HidP_GetScaledUsageValue 8, HidP_GetUsageValue 8,
        HidP_GetUsagesEx 7, HidP_GetValueCaps 4;
    -1i32 as usize => JetAttachDatabase2W 4, JetBeginSessionW 4, JetCloseTable 2, JetCreateInstanceW 2, JetGetTableColumnInfoW 6, JetInit 1,
        JetMove 4, JetOpenDatabaseW 5, JetOpenTableW 7, JetRetrieveColumn 8, JetSetSystemParameterW 5, JetTerm 1, JetCloseDatabase 3,
        JetDetachDatabase2W 3, JetEndSession 2, JetGetSystemParameterW 6;
    usize::MAX => SetupDiCreateDeviceInfoList 2, SetupDiOpenDevRegKey 6;
    { err(10108); -1i32 as usize } => WSASetServiceW 3, WSADuplicateSocketW 3, WSAEnumNameSpaceProvidersW 2, WSCEnumProtocols 4, WSCGetProviderPath 4;
    0xC000_0002 => CallNtPowerInformation 5, LsaConnectUntrusted 1, LsaLogonUser 14;
    0xC000_00BB => BCryptImportKeyPair 7, BCryptVerifySignature 7, BCryptGenerateSymmetricKey 7, BCryptDecrypt 10, BCryptSetProperty 5;
    0x8028_400F => Tbsi_Get_TCG_Log_Ex 3, Tbsi_GetDeviceInfo 2, Tbsip_Submit_Command 7;
    0x8009_0029 => NCryptCreateClaim 8, NCryptCreatePersistedKey 6, NCryptExportKey 8, NCryptFinalizeKey 2, NCryptFreeObject 1, NCryptGetProperty 6,
        NCryptImportKey 8, NCryptIsAlgSupported 3, NCryptOpenKey 5, NCryptOpenStorageProvider 3, NCryptSetProperty 5, NCryptSignHash 8,
        NCryptDecrypt 8, NCryptDeleteKey 2;
    0x8009_0305 => QuerySecurityPackageInfoW 2;
    0x8009_0302 => SspiEncodeAuthIdentityAsStrings 4;
    &SSPI as *const _ as usize => InitSecurityInterfaceA 0, InitSecurityInterfaceW 0;
    0x800B_0100 => WinVerifyTrust 3;
    // Nessun altro programma da comandare.
    0x8004_01E3 => GetActiveObject 3, RegisterActiveObject 4;
    NIENTE_3D => CreateDXGIFactory 2, CreateDXGIFactory1 2, CreateDXGIFactory2 3, D3D11CreateDevice 10, D3D12CreateDevice 4,
        DCompositionCreateDevice 3, DCompositionCreateDevice3 3, DCompositionCreateSurfaceHandle 3;
    NON_C_E => RoActivateInstance 2, RoGetActivationFactory 3;
    NON_FATTO => ActivateAudioInterfaceAsync 5, SHILCreateFromPath 3, QISearch 4, VarCmp 4, VariantCompare 2, MFCreateAlignedMemoryBuffer 3,
        MFCreateAsyncResult 4, MFCreateAttributes 2, MFCreateDXGIDeviceManager 2, MFCreateDXGISurfaceBuffer 5, MFCreateEventQueue 1,
        MFCreateMediaBufferWrapper 4, MFCreateMediaEvent 5, MFCreateMediaType 1, MFCreateMemoryBuffer 2, MFCreatePresentationDescriptor 3,
        MFCreateSample 1, MFCreateStreamDescriptor 4, MFCreateWaveFormatExFromMFMediaType 4, MFFrameRateToAverageTimePerFrame 3,
        MFInitMediaTypeFromWaveFormatEx 3, MFLockDXGIDeviceManager 2, MFUnlockDXGIDeviceManager 0, MFSerializeAttributesToStream 3, MFStartup 2,
        MFTEnumEx 9, MFCreateDeviceSource 2, MFEnumDeviceSources 3, MFCreateSourceReaderFromMediaSource 3, InitPropVariantFromCLSID 2,
        InitPropVariantFromStringVector 3, PSCreateMemoryPropertyStore 2, CoGetInterfaceAndReleaseStream 3, CoMarshalInterThreadInterfaceInStream 3,
        CreateILockBytesOnHGlobal 3, GetHGlobalFromILockBytes 2, PropVariantCopy 2, RoGetAgileReference 4, StgCreateDocfileOnILockBytes 4,
        SHCreateAssociationRegistration 2, SHGetPropertyStoreForWindow 3, SHOpenFolderAndSelectItems 4, SHOpenWithDialog 2, AssocCreate 6,
        CoInternetCreateSecurityManager 3, NdfCreateWebIncident 2, NdfExecuteDiagnosis 2, DwmGetCompositionTimingInfo 2, AccessibleChildren 5,
        UiaGetReservedMixedAttributeValue 1, UiaGetReservedNotSupportedValue 1, CreateBindCtx 2, CreateDataAdviseHolder 1, CreateOleAdviseHolder 1,
        CreateItemMoniker 3, GetRunningObjectTable 2, OleRegEnumVerbs 2, OleRegGetUserType 3, DispInvoke 8, DispGetIDsOfNames 4,
        IUnknown_QueryService 4, PowerRegisterForEffectivePowerModeNotifications 4, DwmSetIconicThumbnail 3, CoMarshalInterface 6,
        CoUnmarshalInterface 3, StgOpenStorageOnILockBytes 6, PSGetPropertyDescriptionListFromString 3, SHGetIDListFromObject 2,
        SHGetKnownFolderItem 5, SHGetNameFromIDList 3, CreateUri 4, CreateAppContainerProfile 6, WerReportAddFile 4, WerReportCloseHandle 1,
        WerReportCreate 4, WerReportSetParameter 4, WerReportSubmit 4, WerReportAddDump 7, MFCreateSensorGroup 2;
    // Vecchie domande e vecchi permessi: sì.
    1 => GlobalFix 1, GlobalUnfix 1, GlobalWire 1, GlobalUnWire 1, SetConsoleActiveScreenBuffer 1, SetConsoleScreenBufferSize 2,
        SetConsoleWindowInfo 3, FlushConsoleInputBuffer 1, SetLocaleInfoA 3, SetLocaleInfoW 3, AddRefActCtx 1, ReleaseActCtx 1, SetComputerNameA 1,
        SetComputerNameW 1, SetProcessWorkingSetSizeEx 4, SetSystemTimeAdjustment 2, ImpersonateSelf 1, SetFileSecurityA 3,
        SetKernelObjectSecurity 3, NeedCurrentDirectoryForExePathA 1, NeedCurrentDirectoryForExePathW 1, InitiateSystemShutdownA 5,
        InitiateSystemShutdownW 5, InitiateSystemShutdownExA 6, InitiateSystemShutdownExW 6, AbortSystemShutdownA 1, AbortSystemShutdownW 1,
        AddAccessAllowedAce 4, AddAccessAllowedAceEx 5, AddAccessDeniedAce 4, AddAccessDeniedAceEx 5, AddAce 5, AddAuditAccessAce 6,
        SetAclInformation 4, SetSecurityDescriptorSacl 4, SetSecurityDescriptorControl 3, CloseEventLog 1, UnlockServiceDatabase 1, IsLFNDriveA 1,
        IsLFNDriveW 1, SetUserGeoID 1, SetCalendarInfoA 4, SetCalendarInfoW 4, SetVolumeLabelA 2, SetVolumeLabelW 2, SetTimeZoneInformation 1,
        SetConsoleHistoryInfo 1, SetCurrentConsoleFontEx 3, CoIsHandlerConnected 1, OpenSCManagerW 3, OpenSCManagerA 3;
    // Zero: tutto bene, o nessuno.
    0 => SetNamedSecurityInfoA 7, BuildTrusteeWithNameA 2, BuildTrusteeWithNameW 2, BuildTrusteeWithSidA 2, BuildExplicitAccessWithNameA 5,
        RegOverridePredefKey 2, RegSetKeySecurity 3, RegDisableReflectionKey 1, RegEnableReflectionKey 1, CoSuspendClassObjects 0,
        CoResumeClassObjects 0, CoRevertToSelf 0, CoImpersonateClient 0, CoFreeAllLibraries 0, CoFreeLibrary 1, CoRegisterChannelHook 2,
        CoRegisterPSClsid 2, CoTreatAsClass 2, OleSetAutoConvert 2, OleLockRunning 3, OleNoteObjectVisible 2, OleSetContainedObject 2,
        OleSetMenuDescriptor 5, LsaFreeMemory 1, IsWellKnownSid 2, IsSystemResumeAutomatic 0, auxGetNumDevs 0, joyGetNumDevs 0, SHSetLocalizedName 3,
        SHPathPrepareForWriteA 4, SHPathPrepareForWriteW 4, SHUpdateImageA 4, SHUpdateImageW 4, SHFlushSFCache 0,
        SHLoadNonloadedIconOverlayIdentifiers 0, DAD_DragEnterEx 3, DAD_DragLeave 0, DAD_DragMove 2, DAD_ShowDragImage 1, DAD_SetDragImage 2,
        DAD_AutoScroll 3, CoAddRefServerProcess 0, CoReleaseServerProcess 0, waveOutSetPitch 2, waveOutSetPlaybackRate 2, waveOutBreakLoop 1,
        waveInStop 1;
    no(18) => Process32First 2, Process32Next 2, Module32First 2, Module32Next 2, Heap32First 3, Heap32ListFirst 2, Heap32ListNext 2, Heap32Next 1,
        FindNextVolumeA 3, FindFirstVolumeMountPointW 3, ReadEventLogA 7, ReadEventLogW 7;
    no(120) => UpdateResourceA 6, BeginUpdateResourceA 2, EndUpdateResourceA 2, CryptDeriveKey 5, CryptEncrypt 7, CryptDecrypt 6, CryptGenKey 4,
        CryptImportKey 6, CryptExportKey 6, CryptSignHashA 6, CryptVerifySignatureA 6, CryptVerifySignatureW 6, CryptGetUserKey 3,
        CryptSetKeyParam 4, CryptGetKeyParam 5, CryptDestroyKey 1, CryptDuplicateHash 4, CryptDuplicateKey 4, CryptEnumProvidersA 6,
        CryptEnumProvidersW 6, CryptEnumProviderTypesA 6, CryptEnumProviderTypesW 6, CryptGetDefaultProviderA 5, CryptGetDefaultProviderW 5,
        CryptHashSessionKey 3, CryptSetProviderA 2, CryptSetProviderW 2, CryptSetProvParam 4, CryptContextAddRef 3, LogonUserA 6,
        CreateProcessAsUserA 11, CreateProcessWithLogonW 11, EncryptFileA 1, EncryptFileW 1, DecryptFileA 2, DecryptFileW 2, FileEncryptionStatusW 2,
        GetExplicitEntriesFromAclA 3, GetExplicitEntriesFromAclW 3, MakeAbsoluteSD 11, MakeSelfRelativeSD 3, GetKernelObjectSecurity 5,
        GetFileSecurityA 5, AccessCheckByType 11, PrivilegeCheck 3, OpenBackupEventLogA 2, OpenEventLogA 2, OpenEventLogW 2, ReadConsoleInputA 4,
        ReadConsoleInputW 4, PeekConsoleInputA 4, PeekConsoleInputW 4, ReadConsoleOutputA 5, ReadConsoleOutputW 5, CreateMailslotA 4,
        CreateMailslotW 4, GetMailslotInfo 5, SetMailslotInfo 2, OpenJobObjectA 3, OpenJobObjectW 3, OpenWaitableTimerA 3, OpenWaitableTimerW 3,
        ReadFileEx 5, WriteFileEx 5, WNetEnumResourceW 4, LookupPrivilegeNameA 4, LookupPrivilegeNameW 4, LookupPrivilegeDisplayNameA 5,
        LookupPrivilegeDisplayNameW 5, LookupAccountNameA 7, LookupAccountSidA 7, WinHttpQueryAuthSchemes 4, WinHttpSetCredentials 6,
        WinHttpQueryDataAvailable 2, WinHttpSetOption 4, CertNameToStrW 5, CertNameToStrA 5;
    // Nessuna porta seriale.
    no(6) => GetCommConfig 3, GetCommMask 2, GetCommProperties 2, GetCommTimeouts 2, SetCommConfig 3, SetCommMask 2, SetupComm 3, WaitCommEvent 3,
        TransmitCommChar 2, GetDefaultCommConfigA 3, GetDefaultCommConfigW 3, CommConfigDialogA 3, CommConfigDialogW 3, BuildCommDCBA 2,
        BuildCommDCBW 2, BuildCommDCBAndTimeoutsA 3, BuildCommDCBAndTimeoutsW 3;
    // L'elenco dei servizi di Windows si apre, ma è vuoto, e non se ne aggiungono.
    no(1060) => OpenServiceA 3, OpenServiceW 3, EnumDependentServicesA 6, EnumDependentServicesW 6, ControlService 3, DeleteService 1,
        StartServiceA 3, StartServiceW 3, QueryServiceConfigA 4, QueryServiceConfig2A 5, QueryServiceConfig2W 5, ChangeServiceConfigA 11,
        ChangeServiceConfig2A 3, ChangeServiceConfig2W 3, GetServiceDisplayNameA 4, GetServiceDisplayNameW 4, GetServiceKeyNameA 4,
        GetServiceKeyNameW 4, QueryServiceObjectSecurity 5, SetServiceObjectSecurity 3, QueryServiceLockStatusA 4, QueryServiceLockStatusW 4,
        SetServiceStatus 2;
    no(5) => CreateServiceA 13, CreateServiceW 13, LockServiceDatabase 1;
    // Nessuno ci ha fatti partire come servizio.
    no(1063) => StartServiceCtrlDispatcherA 1, StartServiceCtrlDispatcherW 1, RegisterServiceCtrlHandlerA 2, RegisterServiceCtrlHandlerW 2,
        RegisterServiceCtrlHandlerExA 3, RegisterServiceCtrlHandlerExW 3;
    // Il registro non si salva in un file né si carica da un file.
    1314 => RegSaveKeyA 3, RegSaveKeyW 3, RegSaveKeyExA 4, RegSaveKeyExW 4, RegLoadKeyA 3, RegLoadKeyW 3, RegUnLoadKeyA 2, RegUnLoadKeyW 2,
        RegRestoreKeyA 3, RegRestoreKeyW 3, RegReplaceKeyA 4, RegReplaceKeyW 4, RegGetKeySecurity 4;
    2 => midiInGetDevCapsA 3, midiOutGetDevCapsA 3, midiInStop 1, midiInMessage 4, midiOutMessage 4, midiOutGetVolume 2, midiOutSetVolume 2,
        midiOutGetID 2, midiInGetID 2, midiStreamOpen 6, midiStreamClose 1, midiStreamOut 3, midiStreamPause 1, midiStreamPosition 3,
        midiStreamProperty 3, midiStreamRestart 1, midiStreamStop 1, midiConnect 3, midiDisconnect 3, midiOutCachePatches 4,
        midiOutCacheDrumPatches 4, auxGetDevCapsA 3, auxGetDevCapsW 3, auxGetVolume 2, auxSetVolume 2, auxOutMessage 4, mixerOpen 5,
        mixerGetDevCapsA 3, mixerGetDevCapsW 3, mixerGetLineInfoA 3, mixerGetLineControlsA 3, mixerGetControlDetailsA 3, mixerClose 1, mixerMessage 4;
    // Nessuna leva di gioco attaccata.
    167 => joyGetPos 2, joyGetPosEx 2, joyGetDevCapsA 3, joyGetDevCapsW 3, joySetCapture 4, joyReleaseCapture 1, joyGetThreshold 2, joySetThreshold 2;
    NON_FATTO => SHGetImageList 3, SHLoadInProc 1, SHGetInstanceExplorer 1, SHGetLocalizedName 4, SHAssocEnumHandlers 3, SHCreateDataObject 6,
        SHGetPropertyStoreFromIDList 4, SHCreateShellItemArray 5, SHCreateShellItemArrayFromDataObject 3, SHCreateShellItemArrayFromIDLists 3,
        SHGetItemFromObject 3, SHCreateShellFolderView 2, SHCreateShellFolderViewEx 2, StgCreateDocfile 4, StgOpenStorage 6, StgCreateStorageEx 8,
        StgOpenStorageEx 8, StgIsStorageFile 1, StgIsStorageILockBytes 1, StgSetTimes 4, MkParseDisplayName 4, CreateFileMoniker 2,
        CreateClassMoniker 2, CreatePointerMoniker 2, CreateAntiMoniker 1, CreateGenericComposite 3, BindMoniker 4, OleCreate 7, OleCreateFromFile 8,
        OleCreateFromData 7, OleCreateLink 7, OleCreateLinkToFile 7, OleCreateStaticFromData 7, OleLoad 4, OleSave 3, CoGetInstanceFromFile 8,
        CoGetStandardMarshal 6, CoReleaseMarshalData 1, CoQueryProxyBlanket 8, CoQueryClientBlanket 7, CoCopyProxy 2, GetClassFile 2, ReadClassStg 2,
        WriteClassStg 2, ReadFmtUserTypeStg 3, WriteFmtUserTypeStg 3, CreateDataCache 4, OleCreateDefaultHandler 4, OleRegGetMiscStatus 3,
        OleRegEnumFormatEtc 3, OleDoAutoConvert 2, OleGetAutoConvert 2, CoGetTreatAsClass 2, CoGetCallContext 2, CoSwitchCallContext 2,
        CoCancelCall 2;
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
        // Il `TRUSTEE_W` sta a filo coi puntatori: chi per conto di chi, il modo di dirlo (1: un nome), il genere, il nome.
        let at = if SMALL { 3 } else { 4 };
        core::ptr::write_bytes(e, 0, at + 3 * P / 4 + 2);
        copy([mask, mode, inherit].as_ptr(), e, 3);
        *e.add(at + P / 4 + 1) = 1;
        *(e.add(at + if SMALL { 4 } else { 6 }) as *mut usize) = name;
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
    fn AllocateLocallyUniqueId(o: *mut [u32; 2]) -> i32 { static N: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(1000); *o = [N.fetch_add(1, core::sync::atomic::Ordering::Relaxed), 0]; 1 }
    // Il gettone di un processo: qui c'è una persona sola, che è amministratore solo mentre installa (`shell::admin`). Quello che dice sta in `GetTokenInformation`.
    fn OpenProcessToken(_p: usize, _a: u32, o: *mut usize) -> i32 { *o = CreateEventW(0, 1, 0, core::ptr::null()); (*o != 0) as i32 }
    fn DuplicateTokenEx(t: usize, _a: u32, _s: usize, _l: i32, _k: i32, o: *mut usize) -> i32 { DuplicateHandle(usize::MAX, t, usize::MAX, o, 0, 0, 2) }
    fn GetTokenInformation(_t: usize, class: i32, b: *mut u8, n: u32, need: *mut u32) -> i32 {
        let (me, all) = (sid(5, &[21, 1_004_336_348, 1_177_238_915, 682_003_330, 1001]), sid(1, &[0]));
        // `SID_AND_ATTRIBUTES`: dove sta il nome, i segni; i nomi vengono dopo.
        let list = |head: usize, v: &[(Vec<u8>, u32)]| {
            let (mut o, mut at) = (vec![0; head], b as usize + head + 2 * P * v.len());
            for (s, a) in v { o.extend(at.to_le_bytes()); o.extend((*a as usize).to_le_bytes()); at += s.len(); }
            v.iter().for_each(|x| o.extend(&x.0));
            o
        };
        let num = |v: u32| v.to_le_bytes().to_vec();
        let one = |s: Vec<u8>| { let mut o = (b as usize + P).to_le_bytes().to_vec(); o.extend(s); o };
        let v = match class {
            1 => list(0, &[(me, 0)]),
            // Utenti, tutti, e chi è entrato adesso.
            2 => {
                let mut v = vec![(sid(5, &[32, 545]), 7), (all, 7), (sid(5, &[5, 0, 1]), 0xC000_0007)];
                if shell::admin() { v.push((sid(5, &[32, 544]), 15)); }
                let mut o = list(P, &v);
                o[0] = v.len() as u8;
                o
            }
            // `SeChangeNotifyPrivilege`, che hanno tutti.
            3 => [1u32, 23, 0, 3].iter().flat_map(|x| x.to_le_bytes()).collect(),
            4 => one(me),
            5 => one(sid(5, &[21, 1_004_336_348, 1_177_238_915, 682_003_330, 513])),
            6 | 11 | 30 | 31 => vec![0; P],
            18 | 20 if shell::admin() => num(if class == 18 { 2 } else { 1 }),
            8 | 12 | 18 => num(1),
            10 => { let mut o = vec![0; 56]; o[8] = 1; o[24] = 1; o }
            // Elevato, con limiti, virtuale, con accesso all'interfaccia, chiuso in un contenitore: no.
            20 | 21 | 23 | 24 | 26 | 29 | 40 => num(0),
            25 => list(0, &[(sid(16, &[if shell::admin() { 12288 } else { 8192 }]), 0x60)]),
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
    fn GetTimeZoneInformationForYear(_y: u16, _z: usize, o: *mut u16) -> i32 { GetTimeZoneInformation(o); 1 }
    fn GetProcessDpiAwareness(_p: usize, o: *mut i32) -> i32 { *o = 1; 0 }
    fn GetDpiForShellUIComponent(_k: i32) -> u32 { 96 }
    fn GetScaleFactorForDevice(_k: i32) -> i32 { 100 }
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
        let p = LocalAlloc(0x40, 3 * size_of::<usize>() + 2 + 2 * n as usize) as *mut usize;
        copy(s, p.add(3) as *mut u16, n as usize);
        (*p, *p.add(1), *o) = (n as usize, p.add(3) as usize, p);
        0
    }
    fn WindowsCreateStringReference(s: *const u16, n: u32, h: *mut usize, o: *mut *mut usize) -> i32 {
        (*h, *h.add(1), *h.add(2)) = (n as usize, s as usize, 1);
        *o = if n == 0 { core::ptr::null_mut() } else { h };
        0
    }
    fn WindowsDeleteString(p: *mut usize) -> i32 { if !p.is_null() && *p.add(2) == 0 { crate::k32::LocalFree(p as _); } 0 }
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
