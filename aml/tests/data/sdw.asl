// Il controller SoundWire come lo descrivono i portatili Intel (scritto da noi sul modello della norma MIPI DisCo).
DefinitionBlock ("", "DSDT", 2, "HAIKU", "SDW", 1)
{
    OperationRegion (NVS, SystemMemory, 0x1000, 0x10)
    Field (NVS, ByteAcc, NoLock, Preserve) { XTAL, 8, CODC, 8 }

    Device (\_SB.PC00) { Name (_ADR, Zero) }
    Device (\_SB.PC00.HDAS)
    {
        Name (_ADR, 0x001F0003)
        // Un altro figlio con una descrizione sua: non è lui.
        Device (IDA)
        {
            Name (_ADR, 0x10000000)
            Name (_DSD, Package () { ToUUID ("daffd814-6eba-4d8c-8a91-bc9bbf4aa301"), Package () { Package () { "mipi-sdw-master-count", 4 } } })
        }
        Device (SNDW)
        {
            Name (_ADR, 0x40000000)
            Name (_DSD, Package ()
            {
                ToUUID ("daffd814-6eba-4d8c-8a91-bc9bbf4aa301"),
                Package () { Package () { "mipi-sdw-sw-interface-revision", 0x00010000 }, Package () { "mipi-sdw-master-count", 4 } },
                ToUUID ("dbb8e3e6-5886-4ba6-8795-1319f52a966b"),
                Package ()
                {
                    Package () { "mipi-sdw-link-0-subproperties", "SWL0" },
                    Package () { "mipi-sdw-link-1-subproperties", SWL1 },
                    Package () { "mipi-sdw-link-2-subproperties", "SWL2" }
                }
            })
            Name (SWL0, Package ()
            {
                ToUUID ("daffd814-6eba-4d8c-8a91-bc9bbf4aa301"),
                Package ()
                {
                    Package () { "mipi-sdw-clock-stop-mode0-supported", One },
                    Package () { "mipi-sdw-max-clock-frequency", 0x00493E00 },
                    Package () { "mipi-sdw-clock-frequencies-supported", Package () { 0x00493E00, 0x00249F00 } },
                    Package () { "intel-sdw-ip-clock", 0x0249F000 },
                    Package () { "intel-quirk-mask", Zero }
                },
                ToUUID ("dbb8e3e6-5886-4ba6-8795-1319f52a966b"),
                Package () { Package () { "mipi-sdw-clock-stop-mode0", "CSM0" } }
            })
            Name (SWL1, Package ()
            {
                ToUUID ("daffd814-6eba-4d8c-8a91-bc9bbf4aa301"),
                Package () { Package () { "intel-quirk-mask", 2 } }
            })
            Method (SWL2, 0, NotSerialized)
            {
                Return (Package ()
                {
                    ToUUID ("daffd814-6eba-4d8c-8a91-bc9bbf4aa301"),
                    Package () { Package () { "intel-sdw-doais", 2 } }
                })
            }
            // Il cristallo di questa macchina è un altro: si corregge la descrizione.
            Method (_INI, 0, NotSerialized)
            {
                If (XTAL) { DerefOf (DerefOf (SWL0 [One]) [3]) [One] = 0x02DC6C00 }
            }
            Device (SWD0)
            {
                Name (_ADR, 0x000030025D071101)
                Method (_STA, 0, NotSerialized) { Return (CODC * 0x0F) }
            }
        }
    }
}
