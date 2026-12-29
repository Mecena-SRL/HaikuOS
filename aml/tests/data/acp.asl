// Il coprocessore audio AMD come lo descrivono i portatili (scritto da noi: i nomi sono quelli che Linux cerca).
DefinitionBlock ("", "DSDT", 2, "HAIKU", "ACP", 1)
{
    OperationRegion (NVS, SystemMemory, 0x1000, 0x10)
    Field (NVS, ByteAcc, NoLock, Preserve) { WOVS, 8, KIND, 8, HERE, 8 }

    Device (\_SB.PCI0) { Name (_ADR, Zero) }
    Device (\_SB.PCI0.GP17) { Name (_ADR, 0x00080001) }
    Device (\_SB.PCI0.GP17.ACP)
    {
        Name (_ADR, 0x05)
        Method (_WOV, 0, NotSerialized) { Return (WOVS) }
        Method (_DSD, 0, NotSerialized)
        {
            If (KIND == 1)
            {
                Return (Package () { ToUUID ("daffd814-6eba-4d8c-8a91-bc9bbf4aa301"), Package () { Package () { "AcpDmicConnected", One } } })
            }
            Return (Package () { ToUUID ("daffd814-6eba-4d8c-8a91-bc9bbf4aa301"), Package () { Package () { "AcpDmicConnected", Zero }, Package () { "acp-audio-config-flag", 0x10 } } })
        }
        // Il controller SoundWire: stesso nome, altro numero.
        Device (SDWC)
        {
            Name (_ADR, 0x05)
            Name (_DSD, Package () { ToUUID ("daffd814-6eba-4d8c-8a91-bc9bbf4aa301"), Package () { Package () { "acp-audio-device-type", 0x05 } } })
        }
        Device (PDMC)
        {
            Name (_ADR, 0x02)
            Method (_STA, 0, NotSerialized) { If (HERE) { Return (0x0F) } Return (Zero) }
            // Il tipo deve essere anche il suo numero.
            Method (_DSD, 0, Serialized)
            {
                Name (PKG, Package () { ToUUID ("daffd814-6eba-4d8c-8a91-bc9bbf4aa301"), Package () { Package () { "acp-audio-device-type", 0x02 } } })
                If (KIND == 3) { DerefOf (DerefOf (PKG [1]) [0]) [1] = 3 }
                If (KIND >= 2) { Return (PKG) }
                Return (Package () { ToUUID ("daffd814-6eba-4d8c-8a91-bc9bbf4aa301"), Package () { Package () { "acp-audio-device-type", Zero } } })
            }
        }
    }
}
