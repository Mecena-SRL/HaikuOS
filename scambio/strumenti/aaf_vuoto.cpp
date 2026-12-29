// Fa un AAF senza niente dentro, con le classi e le definizioni che scrive `src/aaf_scrive.rs`. Serve solo quando se ne
// aggiunge una: poi `aaf_vuoto.py` lo riduce a `src/aaf_vuoto.z`. Con la libreria ufficiale (AAF SDK 1.2.0, sourceforge.net/projects/aaf):
//   g++ -fpermissive -w -DOS_UNIX -DCOMPILER_GCC_INTEL_X86_64 -Iinclude aaf_vuoto.cpp -Llib -laaflib -laafiid -ldl -luuid -o vuoto
//   LD_LIBRARY_PATH=bin ./vuoto vuoto.aaf && python3 aaf_vuoto.py vuoto.aaf ../src/aaf_vuoto.z
#include <stdio.h>
#include <stdlib.h>
#include <initializer_list>
#include "AAF.h"
#include "AAFClassDefUIDs.h"
#include "AAFCodecDefs.h"
#include "AAFContainerDefs.h"
#include "AAFDataDefs.h"
#include "AAFFileKinds.h"
#include "AAFInterpolatorDefs.h"
#include "AAFOperationDefs.h"
#include "AAFParameterDefs.h"
#include "AAFResult.h"
#include "AAFTypeDefUIDs.h"
#define V(x) { HRESULT r = (x); if (r) { printf("riga %d: %x\n", __LINE__, r); exit(1); } }

static IAAFDictionary* D;
template <class T> static T* nuovo(aafUID_constref classe, REFIID iid) {
    IAAFClassDef* c;
    T* o;
    V(D->LookupClassDef(classe, &c));
    V(c->CreateInstance(iid, (IUnknown**)&o));
    return o;
}
#define NUOVO(T, C) nuovo<IAAF##T>(kAAFClassID_##C, IID_IAAF##T)

static IAAFDataDef* dati(aafUID_constref id) {
    IAAFDataDef* d;
    V(D->LookupDataDef(id, &d));
    return d;
}
static IAAFParameterDef* parametro(aafUID_constref id, const wchar_t* nome) {
    IAAFParameterDef* p = NUOVO(ParameterDef, ParameterDefinition);
    IAAFTypeDef* t;
    V(D->LookupTypeDef(kAAFTypeID_Rational, &t));
    V(p->Initialize(id, nome, nome, t));
    V(D->RegisterParameterDef(p));
    return p;
}
static void operazione(aafUID_constref id, const wchar_t* nome, aafUID_constref specie, int ingressi, bool tempo, IAAFParameterDef* p) {
    IAAFOperationDef* o = NUOVO(OperationDef, OperationDefinition);
    V(o->Initialize(id, nome, nome));
    V(D->RegisterOperationDef(o));
    V(o->SetDataDef(dati(specie)));
    V(o->SetIsTimeWarp(tempo ? kAAFTrue : kAAFFalse));
    V(o->SetNumberInputs(ingressi));
    V(o->AddParameterDef(p));
}

int main(int, char** a) {
    V(AAFLoad(0));
    wchar_t nome[500];
    mbstowcs(nome, a[1], 500);
    aafProductVersion_t v = {0, 1, 0, 0, kAAFVersionReleased};
    aafProductIdentification_t p = {};
    p.companyName = L"HaikuOS", p.productName = L"Moviola", p.productVersion = &v, p.productVersionString = L"0.1.0";
    IAAFFile* f;
    IAAFHeader* h;
    V(AAFFileOpenNewModifyEx(nome, &kAAFFileKind_Aaf4KBinary, 0, &p, &f));
    V(f->GetHeader(&h));
    V(h->GetDictionary(&D));
    IAAFParameterDef* livello = parametro(kAAFParameterDef_Level, L"Level");
    operazione(kAAFOperationDef_MonoAudioGain, L"Mono Audio Gain", kAAFDataDef_Sound, 1, false, parametro(kAAFParameterDef_Amplitude, L"Amplitude"));
    operazione(kAAFOperationDef_MonoAudioPan, L"Mono Audio Pan", kAAFDataDef_Sound, 1, false, parametro(kAAFParameterDef_Pan, L"Pan"));
    operazione(kAAFOperationDef_MonoAudioDissolve, L"Mono Audio Dissolve", kAAFDataDef_Sound, 2, false, livello);
    operazione(kAAFOperationDef_VideoDissolve, L"Video Dissolve", kAAFDataDef_Picture, 2, false, livello);
    operazione(kAAFOperationDef_VideoSpeedControl, L"Video Speed Control", kAAFDataDef_Picture, 1, true, parametro(kAAFParameterDef_SpeedRatio, L"Speed Ratio"));
    dati(kAAFDataDef_Timecode), dati(kAAFDataDef_DescriptiveMetadata);
    IAAFInterpolationDef* i = NUOVO(InterpolationDef, InterpolationDefinition);
    V(i->Initialize(kAAFInterpolationDef_Linear, L"Linear", L"Linear"));
    V(D->RegisterInterpolationDef(i));
    i = NUOVO(InterpolationDef, InterpolationDefinition);
    V(i->Initialize(kAAFInterpolationDef_Power, L"Power", L"Power"));
    V(D->RegisterInterpolationDef(i));
    IAAFContainerDef* c;
    V(D->LookupContainerDef(kAAFContainerDef_AAF, &c));
    V(D->LookupContainerDef(kAAFContainerDef_External, &c));
    IAAFCodecDef* k = NUOVO(CodecDef, CodecDefinition);
    IAAFClassDef* w;
    V(D->LookupClassDef(kAAFClassID_WAVEDescriptor, &w));
    V(k->Initialize(kAAFCodecDef_WAVE, L"WAVE Codec", L"WAVE Codec"));
    V(k->AddEssenceKind(dati(kAAFDataDef_Sound)));
    V(k->SetFileDescriptorClass(w));
    V(D->RegisterCodecDef(k));
    IAAFDictionary2* d2;
    V(D->QueryInterface(IID_IAAFDictionary2, (void**)&d2));
    for (auto x : {L"Scene", L"Take", L"Comments", L"TapeID"}) {
        IAAFTaggedValueDefinition* t = NUOVO(TaggedValueDefinition, TaggedValueDefinition);
        static aafUInt16 n = 0;
        aafUID_t id = {0x6d6f7669, 0x6f6c, n++, {0x80, 0, 'h', 'a', 'i', 'k', 'u', 0}};
        V(t->Initialize(id, x, x));
        V(d2->RegisterTaggedValueDef(t));
    }
    // Una classe entra nel file quando la si chiede.
    for (auto x : {&kAAFClassID_CompositionMob, &kAAFClassID_MasterMob, &kAAFClassID_SourceMob, &kAAFClassID_TimelineMobSlot, &kAAFClassID_EventMobSlot,
                   &kAAFClassID_Sequence, &kAAFClassID_SourceClip, &kAAFClassID_Filler, &kAAFClassID_Transition, &kAAFClassID_OperationGroup,
                   &kAAFClassID_Timecode, &kAAFClassID_DescriptiveMarker, &kAAFClassID_ConstantValue, &kAAFClassID_VaryingValue, &kAAFClassID_ControlPoint,
                   &kAAFClassID_TaggedValue, &kAAFClassID_CDCIDescriptor, &kAAFClassID_PCMDescriptor, &kAAFClassID_TapeDescriptor,
                   &kAAFClassID_NetworkLocator, &kAAFClassID_EssenceData})
        V(D->LookupClassDef(*x, &w));
    V(f->Save());
    V(f->Close());
    return 0;
}
