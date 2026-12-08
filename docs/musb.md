# H616 USB0 (Mentor MUSBMHDRC) in device mode

A programming spec for the H616's USB0 OTG controller used as a USB device, written so that a driver (an `embassy-usb-driver` implementation) can be built from this page alone. It is a clean-room description: it was written only from the sources below, and contains no code or text from Linux, U-Boot or any other driver.

Facts are tagged by where they come from:

- **[M x.y]**: the Mentor "MUSBMHDRC Product Specification and Programming Guide" (rev. 1.900, May 2007), section x.y. Offsets there are the standard MUSB offsets.
- **[W]**: the linux-sunxi wiki page "USB OTG Controller Register Guide" (CC-BY), which gives Allwinner's remapped offsets and the port controller (ISCR) bits. It was written for A10/A20.
- **[H]**: register values measured on our H616 board while the boot ROM's FEL mode was running USB0 as a device the PC had enumerated (`firmware/src/bin/musb-probe.rs`).
- **unverified**: inferred, not stated by any source. Each one has an experiment in [Open questions](#10-open-questions-and-how-to-settle-them).

## 1. Addresses

| Block                               | Address                    | Source                         |
| ----------------------------------- | -------------------------- | ------------------------------ |
| USB0 controller (MUSB core)         | `0x0510_0000`              | [H]                            |
| USB0 port controller (ISCR and PHY) | `0x0510_0400` (base+0x400) | [H], layout [W]                |
| CCU `USB0_CLK_REG`                  | `0x0300_1A70`              | H616 manual, [H]               |
| CCU `USB_BGR_REG`                   | `0x0300_1A8C`              | H616 manual, [H]               |
| GIC interrupt                       | ID 57 (SPI 25)             | H616 manual (vector 0xE4), [H] |

The controller is little-endian [M 3.3.5] and accepts 8-, 16- and 32-bit accesses [M 6]. Byte writes work on the H616: the probe wrote INDEX (0x42) as a byte and each endpoint's window read back differently [H]. Access each register at its own width (8-bit registers as bytes), so that a write never touches a neighbouring register.

The USB region must be mapped as Device memory (non-cacheable, no merging) in the MMU tables.

## 2. Register map at Allwinner offsets

Allwinner moved the registers away from the standard MUSB offsets [W]. Only the offsets below are known; anything else in 0x00-0xFF is unknown.

Access codes, as the Mentor guide defines them [M 3.1]: `rw` read/write; `r` read-only; `set` writing 1 triggers or sets, writing 0 does nothing; `r/set` readable, CPU can only set; `r/clear` readable, CPU can only clear it (by writing 0; writing 1 does nothing); `RC` the whole register clears when read; `self-clearing` the core clears it when the action is done.

### 2.1 Common registers

| AW offset | MUSB offset | Name       | Width | Access   | Notes                                                                             |
| --------- | ----------- | ---------- | ----- | -------- | --------------------------------------------------------------------------------- |
| 0x00+4n   | 0x20+4n     | FIFOn      | 8/32  | see 2.4  | Endpoint n FIFO data port. AW offset **unverified** (open question 2)             |
| 0x40      | 0x01        | POWER      | 8     | mixed    | Reset 0x20 [M]                                                                    |
| 0x41      | 0x60        | DEVCTL     | 8     | mostly r | Reset 0x80 [M]                                                                    |
| 0x42      | 0x0E        | INDEX      | 8     | rw       | Bits 3:0 select the endpoint shown at 0x80-0x9F                                   |
| 0x43      | -           | VEND0      | 8     | rw       | Allwinner-only. Bit 0 BUS_SEL, bit 1 DRQ_SEL: "whether to use DMA" [W]. Write 0   |
| 0x44      | 0x02        | INTRTX     | 16    | **RC**   | Bit 0 = EP0, bit n = TX (IN) endpoint n                                           |
| 0x46      | 0x04        | INTRRX     | 16    | **RC**   | Bit n = RX (OUT) endpoint n; bit 0 unused                                         |
| 0x48      | 0x06        | INTRTXE    | 16    | rw       | Enables for INTRTX. Reset: 1 for EP0 and every implemented TX endpoint [M 3.2.5]  |
| 0x4A      | 0x08        | INTRRXE    | 16    | rw       | Enables for INTRRX. Reset: 1 for every implemented RX endpoint [M 3.2.6]          |
| 0x4C      | 0x0A        | INTRUSB    | 8     | **RC**   | Bus events, table 2.2.3                                                           |
| 0x50      | 0x0B        | INTRUSBE   | 8     | rw       | Enables for INTRUSB, same bit layout. Reset 0x06 (Reset, Resume) [M 3.2.8]        |
| 0x54      | 0x0C        | FRAME      | 16    | r        | Bits 10:0 last received SOF frame number                                          |
| ?         | 0x00        | FADDR      | 8     | rw       | Device address, bits 6:0. AW offset **unknown**; candidate 0x98 (open question 1) |
| ?         | 0x0F        | TESTMODE   | 8     | rw       | AW offset **unknown** (open question 3). Not needed for normal operation          |
| 0xC0      | 0x1F (ep0)  | CONFIGDATA | 8     | r        | Per [W]. Core options, table 2.2.6                                                |

The wiki also lists EPINFO 0x78, RAMINFO 0x79, LINKINFO 0x7A, VPLEN 0x7B, HS_EOF1 0x7C, FS_EOF1 0x7D, LS_EOF1 0x7E. Neither our H616 dump nor the wiki's own A20 dump agrees with that; see section 3.3. A driver does not need them, except RAMINFO to size the FIFO RAM (open question 4).

Interrupt status registers:

- **On the H616 they are write-1-to-clear, not clear-on-read** (measured 2026-12-07): a handler that only read INTRUSB took Suspend 20 000 times in 100 ms, with interrupts stopped from reaching any task; writing the value read back to INTRUSB, INTRTX and INTRRX ended it. The Mentor guide's core clears them on read [M 3.2.3, 3.2.4, 3.2.7]. Read each once in the handler and write back what was read, which clears only the flags seen.
- Reading them may still clear them, so a debug dump can lose a flag: read them only in the handler.
- Status bits are set whether or not their enable bit is set; the enable only controls whether the interrupt line asserts [M 3.2.5]. (The FEL dump shows SOF pending while SOF was not enabled [H].)
- The line stays asserted while an enabled flag is pending, so configure GIC ID 57 as level-sensitive.

### 2.2 Common register bits

#### 2.2.1 POWER (0x40) [M 3.2.2]

| Bit | Name           | CPU access | Device-mode meaning                                                                                           |
| --- | -------------- | ---------- | ------------------------------------------------------------------------------------------------------------- |
| 7   | ISOUpdate      | rw         | ISO IN only: wait for SOF before sending. Write 0                                                             |
| 6   | SoftConn       | rw         | 1 = PHY drives D+/D- (device visible to the host), 0 = lines tri-stated (disconnected). 0 after reset [M 8.2] |
| 5   | HSEnab         | rw         | 1 = negotiate high speed during bus reset; 0 = full speed only. **Reset value is 1**                          |
| 4   | HSMode         | r          | 1 = high speed was negotiated. Valid once the Reset interrupt has fired                                       |
| 3   | Reset          | r          | Reset signalling present on the bus (read-only in device mode)                                                |
| 2   | Resume         | rw         | Set to drive resume signalling (remote wakeup); clear after 10 ms (2-15 ms) [M 10.1]                          |
| 1   | SuspendMode    | r          | Set on entry to suspend; cleared when the CPU reads INTRUSB or sets Resume                                    |
| 0   | EnableSuspendM | rw         | Lets the core drive the PHY's SUSPENDM output (PHY suspends with the bus). Write 0                            |

Write POWER from a software shadow (`SoftConn | HSEnab [| Resume]`), not by read-modify-write.

#### 2.2.2 DEVCTL (0x41) [M 3.2.12]

| Bit | Name     | Meaning in device mode                                                                        |
| --- | -------- | --------------------------------------------------------------------------------------------- |
| 7   | B-Device | r. 1 = core is the OTG "B" device (ID high). Valid during a session                           |
| 6   | FSDev    | r. Host mode only                                                                             |
| 5   | LSDev    | r. Host mode only                                                                             |
| 4:3 | VBus     | r. 00 below SessionEnd, 01 above SessionEnd, 10 above AValid, 11 above VBusValid              |
| 2   | HostMode | r. 1 = core is acting as host. Must read 0                                                    |
| 1   | HostReq  | rw. Host negotiation request. Write 0                                                         |
| 0   | Session  | As a B device, set and cleared by the core when VBUS comes and goes. Do not write (see below) |

As a B device the core sets Session itself when VBUS rises above Session Valid [M 14.2]. A CPU write of 1 starts the Session Request Protocol (VBUS pulsing) [M 14.1], and clearing it while the bus is not suspended is undefined [M 3.2.12]. A device driver should leave DEVCTL alone.

#### 2.2.3 INTRUSB (0x4C, RC) and INTRUSBE (0x50) [M 3.2.7]

| Bit | Name    | Device-mode meaning                                        | Enable? |
| --- | ------- | ---------------------------------------------------------- | ------- |
| 7   | VBusErr | A-device only                                              | no      |
| 6   | SessReq | A-device only                                              | no      |
| 5   | Discon  | Session ended (VBUS fell below Session Valid) [M 12.2, 18] | yes     |
| 4   | Conn    | Host mode only                                             | no      |
| 3   | SOF     | Start of frame (every 1 ms FS, 125 us HS)                  | no      |
| 2   | Reset   | Bus reset detected                                         | yes     |
| 1   | Resume  | Resume signalling detected while suspended                 | yes     |
| 0   | Suspend | Bus idle for 3 ms                                          | yes     |

Recommended INTRUSBE: `0x27` (Discon, Reset, Resume, Suspend). FEL used `0x07` [H].

#### 2.2.4 INTRTX / INTRRX / INTRTXE / INTRRXE

One bit per endpoint. INTRTX bit 0 is endpoint 0 (both directions); bits 1-15 are IN endpoints. INTRRX bits 1-15 are OUT endpoints. Bits for endpoints the core does not implement read 0 [M 3.2.3].

#### 2.2.5 INDEX (0x42)

Selects which endpoint's registers appear at 0x80-0x9F. Write it before every access to that window [M 3.2.10]. It is a single global: code that changes INDEX must not be interrupted by other code that changes it (see section 8).

#### 2.2.6 CONFIGDATA [M 3.3.5]

| Bit | Name       | Meaning                                                    |
| --- | ---------- | ---------------------------------------------------------- |
| 7   | MPRxE      | Bulk OUT packet combining option present (MaxP multiplier) |
| 6   | MPTxE      | Bulk IN packet splitting option present (MaxP multiplier)  |
| 5   | BigEndian  | Always 0                                                   |
| 4   | HBRxE      | High-bandwidth ISO/interrupt OUT present                   |
| 3   | HBTxE      | High-bandwidth ISO/interrupt IN present                    |
| 2   | DynFIFO    | Dynamic FIFO sizing present (needed for section 2.3.5)     |
| 1   | SoftConE   | Always 1                                                   |
| 0   | UTMI width | 0 = 8-bit                                                  |

The A20 dump in [W] reads 0xDE at 0xC0: every option above present, including the MaxP multiplier.

### 2.3 Indexed endpoint registers (0x80-0x9F, select with INDEX)

| AW offset | MUSB offset | INDEX = 0 (EP0)    | INDEX = 1..N                                                   | Width |
| --------- | ----------- | ------------------ | -------------------------------------------------------------- | ----- |
| 0x80      | 0x10        | -                  | TXMAXP                                                         | 16    |
| 0x82      | 0x12        | CSR0L              | TXCSRL                                                         | 8     |
| 0x83      | 0x13        | CSR0H              | TXCSRH                                                         | 8     |
| 0x84      | 0x14        | -                  | RXMAXP                                                         | 16    |
| 0x86      | 0x16        | -                  | RXCSRL                                                         | 8     |
| 0x87      | 0x17        | -                  | RXCSRH                                                         | 8     |
| 0x88      | 0x18        | COUNT0 (bits 6:0)  | RXCOUNT (bits 12:0)                                            | 16    |
| 0x8A-0x8F | 0x1A-0x1D   | TYPE0, NAKLIMIT0   | TXTYPE, TXINTERVAL, RXTYPE, RXINTERVAL: host mode only, ignore | 8     |
| 0x90      | 0x62        | -                  | TXFIFOSZ                                                       | 8     |
| 0x92      | 0x64        | -                  | TXFIFOADD                                                      | 16    |
| 0x94      | 0x63        | -                  | RXFIFOSZ                                                       | 8     |
| 0x96      | 0x66        | -                  | RXFIFOADD                                                      | 16    |
| 0x98      | ?           | 0x05 under FEL [H] | 0                                                              | ?     |

Registers of an endpoint the core does not implement, or has not been configured, behave undefined [M 3.3].

#### 2.3.1 CSR0L (0x82, INDEX = 0), device mode [M 3.3.1]

| Bit | Name             | CPU access         | Meaning                                                                                                 |
| --- | ---------------- | ------------------ | ------------------------------------------------------------------------------------------------------- |
| 7   | ServicedSetupEnd | set, self-clearing | Write 1 to clear SetupEnd                                                                               |
| 6   | ServicedRxPktRdy | set, self-clearing | Write 1 to clear RxPktRdy (the packet has been read)                                                    |
| 5   | SendStall        | set, self-clearing | Write 1 to end the current control transfer with STALL                                                  |
| 4   | SetupEnd         | r                  | Control transfer ended before DataEnd was set (host aborted). FIFO is flushed; interrupt raised         |
| 3   | DataEnd          | set, self-clearing | Write 1 with the last TxPktRdy, with the last ServicedRxPktRdy, or for a zero-data request              |
| 2   | SentStall        | r/clear            | A STALL was sent. Clear by writing 0                                                                    |
| 1   | TxPktRdy         | r/set              | Write 1 after loading an IN packet; core clears it when the host ACKs, and raises the EP0 interrupt     |
| 0   | RxPktRdy         | r                  | A packet (SETUP or OUT data) is in the FIFO. **Never written directly**: clear it with ServicedRxPktRdy |

CSR0H (0x83) bit 0 is FlushFIFO (set, self-clearing): flushes the EP0 FIFO and clears TxPktRdy/RxPktRdy. Use it only while TxPktRdy or RxPktRdy is set; at other times it can corrupt data [M 3.3.2].

CSR0L writes are built from constants, never read-modify-write. Every write in the table below has bit 2 = 0 and so also clears SentStall; always read CSR0L and handle SentStall first (section 6.1).

| Action                                 | Value  |
| -------------------------------------- | ------ |
| Setup read, request has a data stage   | `0x40` |
| Setup read, zero-data request accepted | `0x48` |
| Setup or OUT data read, reject (stall) | `0x60` |
| OUT data packet read, more expected    | `0x40` |
| Last OUT data packet read              | `0x48` |
| IN packet loaded, more to come         | `0x02` |
| Last (short or zero-length) IN packet  | `0x0A` |
| Stall during an IN data stage          | `0x20` |
| Clear SentStall                        | `0x00` |
| Clear SetupEnd                         | `0x80` |

COUNT0 (0x88, INDEX = 0): bytes in the EP0 FIFO, valid only while RxPktRdy is set [M 3.3.3].

#### 2.3.2 TXMAXP / RXMAXP (0x80 / 0x84) [M 3.3.7, 3.3.10]

- Bits 10:0: maximum payload in bytes. Must equal the endpoint descriptor's wMaxPacketSize; must not exceed the FIFO size.
- Bits 15:11: multiplier minus 1 (bulk splitting/combining and high-bandwidth options). **Write 0.**
- Do not write TXMAXP while the TX FIFO holds data; if it is changed after packets have been sent, flush the FIFO afterwards [M 3.3.7, 8.4.1].

#### 2.3.3 TXCSRL / TXCSRH (0x82 / 0x83, INDEX = n), device mode [M 3.3.8, 3.3.9]

| Bit | TXCSRL       | CPU access         | Meaning                                                                                                       |
| --- | ------------ | ------------------ | ------------------------------------------------------------------------------------------------------------- |
| 7   | IncompTx     | r/clear            | High-bandwidth ISO only; always 0 otherwise                                                                   |
| 6   | ClrDataTog   | set                | Reset the data toggle to DATA0                                                                                |
| 5   | SentStall    | r/clear            | A STALL was sent; the FIFO was flushed and TxPktRdy cleared. Clear by writing 0                               |
| 4   | SendStall    | rw                 | 1 = answer IN tokens with STALL until cleared. No effect on ISO endpoints                                     |
| 3   | FlushFIFO    | set, self-clearing | Flush the oldest packet; clears TxPktRdy; raises the TX interrupt. Only while TxPktRdy or FIFONotEmpty is set |
| 2   | UnderRun     | r/clear            | An IN token came while TxPktRdy was clear (the core answered NAK). Clear by writing 0                         |
| 1   | FIFONotEmpty | r/clear            | At least one packet is in the FIFO                                                                            |
| 0   | TxPktRdy     | r/set              | Write 1 after loading a packet; core clears it when the packet is ACKed and raises the TX interrupt           |

| Bit | TXCSRH     | Value for bulk/interrupt IN | Meaning                                                                                |
| --- | ---------- | --------------------------- | -------------------------------------------------------------------------------------- |
| 7   | AutoSet    | 0                           | Core sets TxPktRdy itself when MaxP bytes are loaded                                   |
| 6   | ISO        | 0                           | 1 = isochronous                                                                        |
| 5   | Mode       | 1                           | 1 = endpoint is TX. Only matters if TX and RX of this number share a FIFO [M 22.1.1.1] |
| 4   | DMAReqEnab | 0                           | DMA request                                                                            |
| 3   | FrcDataTog | 0                           | Toggle without waiting for ACK (interrupt-endpoint rate feedback)                      |
| 2   | DMAReqMode | 0                           | Must not be cleared before or together with DMAReqEnab                                 |

So write TXCSRH = `0x20`. FEL used `0x20` on its IN endpoint [H].

TXCSRL writes: the r/clear bits (7, 5, 2, 1) are cleared by a 0, so a careless write discards status. Build each write as `keep | (current & 0x10) | action`, where `keep = 0xA6` writes 1 to bits 7, 5, 2 and 1 (no effect) and `current & 0x10` preserves SendStall:

| Action                     | Write                   |
| -------------------------- | ----------------------- |
| Packet loaded, send it     | `0xA6 \| stall \| 0x01` |
| Stall the endpoint         | `0xA6 \| 0x10`          |
| Unstall and reset toggle   | `0xA6 \| 0x40`          |
| Reset toggle (not stalled) | `0xA6 \| 0x40`          |
| Clear SentStall            | `0x86 \| stall`         |
| Clear UnderRun             | `0xA2 \| stall`         |
| Flush                      | `0xA6 \| stall \| 0x08` |

(`stall` = `current & 0x10`.) Never write bit 0 = 1 unless a new packet was just loaded: if TxPktRdy is read as 1, the core then sends and clears it, and a write-back of 1 sends stale FIFO contents again.

#### 2.3.4 RXCSRL / RXCSRH (0x86 / 0x87, INDEX = n), device mode [M 3.3.11, 3.3.12]

| Bit | RXCSRL     | CPU access         | Meaning                                                                                                                 |
| --- | ---------- | ------------------ | ----------------------------------------------------------------------------------------------------------------------- |
| 7   | ClrDataTog | set                | Reset the data toggle to DATA0                                                                                          |
| 6   | SentStall  | r/clear            | A STALL was sent. Clear by writing 0                                                                                    |
| 5   | SendStall  | rw                 | 1 = answer OUT data with STALL until cleared                                                                            |
| 4   | FlushFIFO  | set, self-clearing | Flush the next packet; clears RxPktRdy. Only while RxPktRdy is set                                                      |
| 3   | DataError  | r                  | ISO only: CRC or bit-stuff error                                                                                        |
| 2   | OverRun    | r/clear            | ISO only: packet could not be stored                                                                                    |
| 1   | FIFOFull   | r                  | No more packets fit in the FIFO                                                                                         |
| 0   | RxPktRdy   | r/clear            | A packet is in the FIFO (core already ACKed it; it NAKs further OUTs until cleared). Clear by writing 0 after unloading |

| Bit | RXCSRH     | Value for bulk/interrupt OUT | Meaning                                                       |
| --- | ---------- | ---------------------------- | ------------------------------------------------------------- |
| 7   | AutoClear  | 0                            | Core clears RxPktRdy itself when MaxP bytes are unloaded      |
| 6   | ISO        | 0                            | 1 = isochronous                                               |
| 5   | DMAReqEnab | 0                            |                                                               |
| 4   | DisNyet    | 0 (bulk), 1 (HS interrupt)   | Disable NYET; high speed only. Set for interrupt OUT [M 23.1] |
| 3   | DMAReqMode | 0                            |                                                               |
| 0   | IncompRx   | r/clear                      | High-bandwidth ISO only                                       |

RXCSRL writes: build as `keep | (current & 0x20) | action` with `keep = 0x45` (bits 6, 2, 0 written 1: no effect):

| Action                          | Write                   |
| ------------------------------- | ----------------------- |
| Packet unloaded, release FIFO   | `0x44 \| stall`         |
| Stall the endpoint              | `0x45 \| 0x20`          |
| Unstall and reset toggle        | `0x45 \| 0x80`          |
| Clear SentStall                 | `0x05 \| stall`         |
| Flush (only if RxPktRdy is set) | `0x45 \| stall \| 0x10` |

(`stall` = `current & 0x20`.) Writing 0 to bit 0 by accident drops a received packet.

RXCOUNT (0x88, INDEX = n): bytes of the packet at the head of the RX FIFO, valid only while RxPktRdy is set [M 3.3.13].

#### 2.3.5 Dynamic FIFO registers (0x90-0x97, INDEX = 1..N) [M 3.10, 19]

| Register              | Bits                                                                                                                          |
| --------------------- | ----------------------------------------------------------------------------------------------------------------------------- |
| TXFIFOSZ / RXFIFOSZ   | Bit 4 DPB (1 = double-packet buffering, FIFO is twice the size). Bits 3:0 SZ: packet size = 2^(SZ+3) bytes, SZ 0..9 = 8..4096 |
| TXFIFOADD / RXFIFOADD | Bits 12:0: FIFO start address in the FIFO RAM in units of 8 bytes                                                             |

EP0's FIFO is fixed: 64 bytes at RAM address 0 [M 19]. Endpoints 1..N each get a TX FIFO and an RX FIFO, which firmware must place so that no two active FIFOs overlap and each is at least MaxP bytes [M 19]. The wiki's formula agrees: size = 2^(SZ+3), address = offset >> 3 [W].

### 2.4 FIFO data ports [M 3.4]

- One port per endpoint. Writing it loads the endpoint's TX FIFO; reading it unloads the RX FIFO. It is a port: every access uses the same address.
- 8-, 16- or 32-bit accesses are allowed, but all accesses for one packet must have the same width; only the last access may carry fewer bytes, to finish an odd length. Bytes are little-endian: the first byte is bits 7:0 [M 6].
- Writing several packets in a burst is not supported: set TxPktRdy (or clear RxPktRdy) after each packet.
- After a STALL on endpoints 1..15 the FIFO is completely flushed.
- Recommended for a first driver: byte accesses only. Switch to 32-bit words plus trailing bytes after open question 2 confirms that works.
- Where the ports are on Allwinner: **unverified**, see open question 2. Best evidence: 0x00 + 4n.

### 2.5 Port controller (base + 0x400)

| Offset      | Name     | Width | Source                                             |
| ----------- | -------- | ----- | -------------------------------------------------- |
| 0x400       | ISCR     | 32    | [W]                                                |
| 0x404       | PHY_CTRL | 16    | [W] (A10 PHY bit-bang access)                      |
| 0x408       | PHY_BIST | 32    | [W], unknown                                       |
| 0x40C       | PHY_TUNE | 32    | [W]                                                |
| 0x410-0x424 | ?        | 32    | H616 only, undocumented. FEL values in section 3.2 |

ISCR bits [W]:

| Bits  | Name                 | Access | Meaning                                         |
| ----- | -------------------- | ------ | ----------------------------------------------- |
| 30    | VBUS_VALID_FROM_DATA | rw     | VBUS valid derived from the data lines          |
| 29    | VBUS_VALID_FROM_VBUS | rw     | External VBUS pin status                        |
| 28    | EXT_ID_STATUS        | r      | External ID pin                                 |
| 27    | EXT_DM_STATUS        | r      | D- line level                                   |
| 26    | EXT_DP_STATUS        | r      | D+ line level                                   |
| 25    | MERGED_VBUS_STATUS   | r      | The VBUS-valid the core sees                    |
| 24    | MERGED_ID_STATUS     | r      | The ID the core sees (1 = high = B device)      |
| 17    | ID_PULLUP_EN         | rw     | Pull-up on ID                                   |
| 16    | DPDM_PULLUP_EN       | rw     | Pull-ups on D+/D-                               |
| 15:14 | FORCE_ID             | rw     | 00 off, 10 force low, 11 force high             |
| 13:12 | FORCE_VBUS_VALID     | rw     | 00 off, 10 force low, 11 force high             |
| 11:10 | VBUS_VALID_SRC       | rw     | Meaning unknown                                 |
| 7     | HOSC_EN              | rw     | Meaning unknown                                 |
| 6     | VBUS_CHANGE_DETECT   | W1C    | VBUS changed                                    |
| 5     | ID_CHANGE_DETECT     | W1C    | ID changed                                      |
| 4     | DPDM_CHANGE_DETECT   | W1C    | D+/D- changed                                   |
| 3:0   | interrupt enables    | rw     | Wake, VBUS, ID, D+/D- change interrupts. Keep 0 |

When modifying ISCR, write bits 6:4 as 0 unless the intent is to clear those flags.

## 3. Measured FEL state, decoded

### 3.1 CCU and interrupt

| Register       | Value         | Decode                                                                                                                                                                                 |
| -------------- | ------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `USB0_CLK_REG` | `0x6000_0000` | Bit 30 USB PHY0 reset de-asserted; bit 29 USB PHY0 clock on                                                                                                                            |
| `USB_BGR_REG`  | `0x0140_0140` | Bit 24 USBOTG reset de-asserted; bit 8 USBOTG bus clock gate open. Bits 22 and 6 are also set: they belong to another block (see the H616 manual) and this driver must not change them |
| GIC            | ID 57         | OTG controller interrupt                                                                                                                                                               |

### 3.2 Controller registers under FEL

| Address (word) | Value         | Decode                                                                                                                                                                                                                 |
| -------------- | ------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0x40           | `0x0002_9940` | POWER = 0x40: SoftConn = 1, **HSEnab = 0** (FEL runs full speed only), not suspended. DEVCTL = 0x99: B-Device = 1, VBus = 11 (above VBusValid), HostMode = 0, Session = 1. INDEX = 2 (FEL last touched EP2). VEND0 = 0 |
| 0x48           | `0x0002_0005` | INTRTXE = 0x0005: EP0 and IN EP2. INTRRXE = 0x0002: OUT EP1                                                                                                                                                            |
| 0x4C           | `0x0000_0308` | INTRUSB = 0x08: SOF pending (not enabled, so latched only). Reading the word cleared it. Byte 0x4D = 0x03: unknown register                                                                                            |
| 0x50           | `0x07`        | INTRUSBE: Suspend, Resume, Reset                                                                                                                                                                                       |
| 0x54           | `0x02FE`      | FRAME: last frame number 766                                                                                                                                                                                           |
| 0x7C           | `0x0002_0000` | Byte 0x7E = 0x02. Does not match the Mentor reset values of the EOF registers the wiki puts here (0x80, 0x77, 0x72): unknown register                                                                                  |

Indexed window:

| INDEX | Word: value         | Decode                                                                                                                  |
| ----- | ------------------- | ----------------------------------------------------------------------------------------------------------------------- |
| 0     | 0x80: `0x0010_0000` | CSR0L = 0x10: **SetupEnd pending** (host ended a control transfer early and FEL had not yet acknowledged it). CSR0H = 0 |
| 0     | 0x98: `0x05`        | Unknown; equals a plausible device address. Reads 0 for INDEX 1-5. Candidate FADDR (open question 1)                    |
| 1     | 0x84: `0x0000_0040` | RXMAXP = 64; RXCSR = 0 (idle)                                                                                           |
| 1     | 0x94: `0x0080_0007` | RXFIFOSZ = 7: 1024 bytes, single-buffered. RXFIFOADD = 0x80: RAM byte 1024                                              |
| 1     | 0x80, 0x90: 0       | No IN EP1: TXMAXP 0, TXFIFOSZ 0 (8 bytes) at address 0, overlapping EP0's FIFO. Harmless only because it is never used  |
| 2     | 0x80: `0x2000_0040` | TXMAXP = 64; TXCSRL = 0; TXCSRH = 0x20 (Mode = TX)                                                                      |
| 2     | 0x90: `0x0100_0007` | TXFIFOSZ = 7: 1024 bytes, single-buffered. TXFIFOADD = 0x100: RAM byte 2048                                             |
| 3-5   | all 0               | Unused. Their existence suggests the core has 5 endpoint pairs, as the A20 has [W]                                      |

FEL's layout, then: EP0 (64 bytes at 0), bulk OUT EP1 (64-byte packets, FIFO 1024-2047), bulk IN EP2 (64-byte packets, FIFO 2048-3071), all single-buffered, full speed. So the FIFO RAM is at least 3072 bytes. Nothing is known to live at 64-1023.

Port controller:

| Address | Value         | Decode                                                                                                                                                                                                                                              |
| ------- | ------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0x400   | `0x4700_CC00` | Bit 30 = 1; D+ high, D- low (bits 26, 27: full-speed idle J with the device pull-up on); merged VBUS = 1; merged ID = 1. FORCE_ID = 11 (forced high); FORCE_VBUS_VALID = 00 (not forced); VBUS_VALID_SRC = 11. Change flags and interrupt enables 0 |
| 0x410   | `0x22`        | Unknown                                                                                                                                                                                                                                             |
| 0x418   | `0x0234_38E4` | Unknown                                                                                                                                                                                                                                             |
| 0x420   | `0x1`         | Unknown                                                                                                                                                                                                                                             |
| 0x424   | `0x8`         | Unknown                                                                                                                                                                                                                                             |

### 3.3 What the wiki's A20 reset dump adds

At reset the A20 reads (byte by byte): 0x00-0x17 all `ee 7d 42 6f`, 0x18 onward 0; 0x40 = 0x20 (POWER reset), 0x41 = 0x80 (DEVCTL reset); 0xC0-0xC8 = `de 55 0b 00 80 77 72 5c 3c`; 0xD4 = `0x05E6_4074` [W].

- Six identical words at 0x00-0x14, then zeros, fits one FIFO port per endpoint for EP0-EP5 at 0x00 + 4n. This is the basis for the FIFO address in section 2.4.
- 0xC0 = 0xDE fits CONFIGDATA. 0xC1 = 0x55 fits EPINFO (5 RX, 5 TX endpoints). 0xC2 = 0x0B fits RAMINFO (no DMA channels, 11 RAM address bits: 2048 32-bit words = 8 KiB). 0xC4-0xC8 = 0x80, 0x77, 0x72, 0x5C, 0x3C are exactly the Mentor reset values of HS_EOF1, FS_EOF1, LS_EOF1, LINKINFO and VPLEN [M 3.7]. So on the A20 these registers sit at 0xC0-0xC8, not at 0x78-0x7E as the wiki's table says. **Unverified on H616.**

## 4. Initialization (device mode, from any prior state)

This works whether the boot ROM ran FEL (controller live and enumerated) or booted from a card (USB untouched).

1. **Disconnect if live.** If `USB_BGR_REG` bit 24 is already 1, write POWER = 0x00 (SoftConn off) and wait at least 50 ms, so the host sees an unplug before the re-enumeration. (The 50 ms is a margin, not from a source.)
1. **Clocks and resets.** In `USB0_CLK_REG`, set bits 29 and 30 (read-modify-write). In `USB_BGR_REG`, clear bit 24 (assert OTG reset), wait 1 us, set bit 8 (gate) and then bit 24 (de-assert). Leave every other bit as found. After this, all MUSB registers hold their reset values; note POWER = 0x20 (HSEnab = 1).
1. **Port controller.** Read ISCR, clear bits 15:10 and 6:4, set bits 15:14 (ID forced high: B device, so peripheral) and 13:12 (VBUS forced valid) and 11:10 (as FEL), write it back. Leave 0x404-0x424 alone, unless open question 6 shows a cold boot leaves them different from FEL's values; then write FEL's values.
1. **Wait for the B-device session.** Poll DEVCTL until B-Device (bit 7) = 1, HostMode (bit 2) = 0 and Session (bit 0) = 1; time out after 100 ms and report it. Do not write DEVCTL.
1. **Core setup.** Write VEND0 = 0x00. Write POWER = 0x00 for full speed, or 0x20 for high speed (section 6.7). SoftConn stays 0.
1. **Quiesce interrupts.** Write INTRTXE = 0, INTRRXE = 0, INTRUSBE = 0. Read INTRTX, INTRRX and INTRUSB once each to discard anything pending.
1. **Identify the core (optional, after open question 4).** Read EPINFO for the endpoint count and RAMINFO for the FIFO RAM size.
1. **Endpoint 0.** INDEX = 0. Read CSR0L. If bit 0 (RxPktRdy) is set, write CSR0H = 0x01 (flush). If bit 4 (SetupEnd) is set, write CSR0L = 0x80. If bit 2 is set, write CSR0L = 0x00. Set the EP0 software state to IDLE.
1. **Endpoints 1..N.** For each: INDEX = n; TXMAXP = 0; RXMAXP = 0; TXCSRH = 0; RXCSRH = 0; TXFIFOSZ/TXFIFOADD/RXFIFOSZ/RXFIFOADD = 0. FIFOs are assigned when an endpoint is enabled (section 7.1).
1. **Enable interrupts.** INTRUSBE = 0x27. INTRTXE = 0x0001 (EP0 only; endpoints add their bits when enabled). INTRRXE = 0x0000. In the GIC: ID 57, level-sensitive, enabled, routed to the CPU.
1. **Connect.** Write POWER = shadow | 0x40 (SoftConn). The core is now "Powered" and answers nothing but a bus reset [M 13.1]. The host resets the bus, which raises the Reset interrupt (section 5.1).

FIFO layout plan for the allocator:

- EP0 owns RAM bytes 0-63 [M 19]. Start allocating at 64.
- Each FIFO: size = the smallest power of two >= max(MaxP, 8); SZ = log2(size) - 3; DPB = 0; ADD = start / 8.
- Align each FIFO to its own size. (The guide asks only for 8-byte units; size alignment is a precaution and matches FEL.)
- Cap the total at 3072 bytes, which FEL proves exists, until RAMINFO is read. EP0 plus five IN and five OUT FIFOs of 64 bytes uses 704 bytes; at high speed, one 512-byte FIFO per bulk direction plus a few 64-byte interrupt FIFOs fits.
- Never enable an endpoint whose FIFO registers are still 0: that FIFO overlaps EP0.

## 5. Interrupt handling

Service order, per the guide's flowchart [M 13.2]: INTRUSB events first (Resume, Suspend, Discon, Reset, SOF), then EP0, then IN endpoints, then OUT endpoints.

1. Read INTRUSB (8-bit), INTRTX (16-bit), INTRRX (16-bit), each exactly once. This clears them and drops the interrupt line.
1. Mask with the enable registers' shadows, OR the results into pending-event atomics, and wake the waiting tasks.
1. Do not touch INDEX or any indexed register in the interrupt handler (section 8).

### 5.1 Bus reset (INTRUSB bit 2)

The core has already done this [M 9.1]:

- FADDR = 0.
- INDEX = 0.
- All endpoint FIFOs flushed.
- All control/status registers cleared.
- **All endpoint interrupt enables set to 1** (INTRTXE and INTRRXE no longer match what software wrote).
- If HSEnab was set, high speed negotiated; POWER.HSMode (bit 4) now tells the speed.

Software must:

1. Set the EP0 state to IDLE and fail any in-flight EP0 operation.
1. Fail or cancel every pending endpoint transfer; treat all endpoints 1..N as disabled. The upper layer re-enables them after SET_CONFIGURATION.
1. Rewrite INTRTXE = 0x0001 and INTRRXE = 0 (or leave them all enabled: a stray flag for an unused endpoint costs one wakeup).
1. Read POWER.HSMode to learn the speed.
1. Forget the device address (any pending SET_ADDRESS is void).
1. Assume MaxP, CSRH and FIFO sizing of endpoints 1..N are lost: "clears all control/status registers" does not say whether MaxP and the FIFO registers survive (open question 5). Reprogram them all when an endpoint is enabled, which the driver does anyway.

### 5.2 Suspend (bit 0) and Resume (bit 1)

- Suspend: no bus activity for 3 ms. POWER.SuspendMode is set; reading INTRUSB clears it. Report suspend upward. With EnableSuspendM = 0 the PHY and clocks keep running, so nothing must be restarted on resume.
- Resume: the host resumed the bus; the core has left suspend by itself. Report resume.
- Remote wakeup (only while suspended and if the host allowed it): write POWER = shadow | 0x04, wait 10 ms (2-15 ms), write POWER = shadow. No Resume interrupt follows a CPU-started resume [M 8.4.4].
- A bus reset can also end suspend; it arrives as the Reset interrupt.

### 5.3 Discon (bit 5)

In device mode: the session ended because VBUS fell [M 12.2]. With VBUS forced valid in ISCR this cannot happen; unplugging then shows up only as Suspend. Report "power removed" if it ever fires.

### 5.4 SOF (bit 3)

Keep disabled: it fires every 1 ms (125 us at high speed). FRAME can be read at any time. If no SOF arrives for about 1 ms the core still pulses SOF without updating FRAME [M 8.4.5].

### 5.5 Endpoint interrupts

| Bit                | Raised when                                                                                                                          |
| ------------------ | ------------------------------------------------------------------------------------------------------------------------------------ |
| INTRTX bit 0 (EP0) | RxPktRdy set (SETUP or OUT data); TxPktRdy cleared (IN packet ACKed); status stage completed; SentStall set; SetupEnd set [M 21.1.5] |
| INTRTX bit n       | TxPktRdy cleared (packet ACKed); SentStall set; FlushFIFO done                                                                       |
| INTRRX bit n       | RxPktRdy set; SentStall set                                                                                                          |

The interrupt says only "look at this endpoint": the handler (or the woken task) reads the endpoint's CSR to find out why.

## 6. Endpoint 0: control transfers

EP0's maximum packet size is fixed at 64; the device descriptor's bMaxPacketSize0 must be 64. A SETUP packet that is not 8 bytes is rejected by the core [M 21.1]. The core parses each SETUP itself to know the direction of the data stage, and turns the FIFO around without help [M 21.1.4]. It also answers the status stage itself: software only says when the data stage is over (DataEnd).

Software keeps one of three states: IDLE, TX (IN data stage), RX (OUT data stage). Plus a flag for a pending SET_ADDRESS.

### 6.1 On every EP0 event

INDEX = 0, read CSR0L, then in this order:

1. **SentStall (bit 2) set**: write CSR0L = 0x00. State = IDLE. Fail the current transfer. Continue with step 2 (a new SETUP may already be waiting).
1. **SetupEnd (bit 4) set**: write CSR0L = 0x80. State = IDLE. Fail the current transfer; drop a pending SET_ADDRESS. Continue: if RxPktRdy is set, the host has already sent a new SETUP.
1. **State IDLE**:
   1. RxPktRdy (bit 0) set: a SETUP is in the FIFO. Go to 6.2.
   1. RxPktRdy clear: the status stage of the previous transfer completed. If a SET_ADDRESS is pending, write FADDR now (6.4). Report the transfer complete.
1. **State TX**: TxPktRdy (bit 1) clear means the last IN packet was ACKed; continue 6.3.
1. **State RX**: RxPktRdy set means an OUT data packet arrived; continue 6.5.

### 6.2 SETUP stage

1. COUNT0 should read 8. Read 8 bytes from the FIFO0 port.
1. Do **not** write CSR0L yet. While RxPktRdy is set the core NAKs everything that follows, so the upper layer can take its time deciding [M 26.1]. The first CSR0L write must combine ServicedRxPktRdy with the decision:

| Request                                 | Decision     | Write CSR0L                              | Next state                                                      |
| --------------------------------------- | ------------ | ---------------------------------------- | --------------------------------------------------------------- |
| No data stage (wLength = 0)             | accept       | `0x48`                                   | IDLE; status-complete interrupt follows                         |
| No data stage                           | reject       | `0x60`                                   | IDLE; core STALLs the status stage; SentStall interrupt follows |
| IN data stage (bmRequestType bit 7 = 1) | send data    | `0x40`, then load the first packet (6.3) | TX                                                              |
| OUT data stage                          | receive data | `0x40`                                   | RX                                                              |
| Any, with a data stage                  | reject       | `0x60`                                   | IDLE; core STALLs the data stage                                |

### 6.3 IN data stage (TX state)

The guide's order: ServicedRxPktRdy first (0x40, from 6.2), then load the FIFO, then TxPktRdy [M 21.1.3].

1. Load up to 64 bytes into FIFO0.
1. If this is the last packet, write CSR0L = `0x0A` (TxPktRdy + DataEnd) and go to IDLE. The status-complete interrupt (6.1 step 3.2) follows when the host's zero-length OUT status packet is ACKed.
1. Otherwise write CSR0L = `0x02`, wait for the EP0 interrupt with TxPktRdy clear, and repeat.

The last packet is the one that completes wLength bytes, or the first one shorter than 64 bytes. If the data is shorter than wLength and a multiple of 64 bytes long, the last packet is a zero-length one: write `0x0A` with nothing loaded [M 21.1.5.2].

The host may end the data stage early (it sends the OUT status after fewer bytes); the core then flushes the FIFO and sets SetupEnd (6.1 step 2) [M 8.4.3]. If the host asks for more data after DataEnd, the core STALLs by itself and sets SentStall [M 21.1.6].

To abort mid-stage: write CSR0L = `0x20` (SendStall); the core STALLs the next IN and sets SentStall.

### 6.4 SET_ADDRESS

1. Accept it like any zero-data request: write CSR0L = `0x48`. Remember the address (wValue bits 6:0) as pending.
1. When the status-complete interrupt comes (state IDLE, no flags), write FADDR = address and clear the pending flag.

The USB spec requires the new address to take effect only after the status stage, and the host waits at least 2 ms before using it, so the write in step 2 is in time. The Mentor guide instead writes FADDR during step 1, which works only if the core holds the old address until the status stage ends [M 21.1.1]; the guide does not say whether it does. Step 2's order is correct in either case. FADDR's Allwinner offset is open question 1.

### 6.5 OUT data stage (RX state)

1. On the EP0 interrupt with RxPktRdy set, read n = COUNT0 and unload n bytes from FIFO0.
1. If more data is expected (total so far < wLength and n = 64): write CSR0L = `0x40`, stay in RX.
1. If it was the last packet (total = wLength, or n < 64): write CSR0L = `0x48` (Serviced + DataEnd), go to IDLE. The core then answers the host's IN status with a zero-length DATA1 packet, and the status-complete interrupt follows.
1. To reject after seeing the data: write `0x60` instead of `0x48`; the core STALLs the status stage.

Set DataEnd promptly after the last packet. What the core does if the host's status IN arrives before DataEnd is set is not clear from the guide's flowcharts (open question 9).

The core STALLs by itself when the host sends more OUT data than wLength (after DataEnd), more than 64 bytes in one packet, or a non-empty status packet [M 21.1.6].

### 6.6 Stall summary

| Situation                     | What software does                         |
| ----------------------------- | ------------------------------------------ |
| Unsupported request, any type | First CSR0L write after the SETUP = `0x60` |
| Abort during IN data stage    | `0x20`                                     |
| Protocol error by the host    | Nothing; core STALLs and sets SentStall    |
| SentStall seen                | Write `0x00`, go IDLE                      |

EP0 STALL ends one transfer only; the next SETUP is accepted normally.

### 6.7 Speed

- Full speed (HSEnab = 0) is what FEL uses and is the simplest bring-up: bulk MaxP 64.
- High speed (HSEnab = 1) works on the H616 with the PHY as FEL leaves it (2026-12-07: POWER read 0x70 after reset, 40 Mbit/s each way in a bulk echo). After the Reset interrupt check POWER.HSMode. At high speed bulk MaxP must be 512 and every endpoint's MaxP must match the descriptor the host reads, so the descriptors depend on the negotiated speed. Do this after full speed works.

## 7. Endpoints 1..N: bulk and interrupt

The core has separate TX and RX FIFOs per endpoint number with dynamic sizing. Each has its own interrupt bit (INTRTX bit n, INTRRX bit n). For a first driver, give each IN and OUT endpoint a distinct number (FEL: OUT 1, IN 2), which avoids the TXCSRH.Mode question (open question 10).

### 7.1 Enable (after SET_CONFIGURATION or SET_INTERFACE)

IN endpoint n:

1. INDEX = n.
1. TXFIFOSZ = SZ, TXFIFOADD = start / 8 (from the allocator).
1. TXMAXP = MaxP (bits 15:11 = 0).
1. TXCSRH = 0x20.
1. If TXCSRL bit 1 (FIFONotEmpty) is set, write the flush (TXCSRL `0xA6 | 0x08`); for a double-buffered FIFO flush twice.
1. Write TXCSRL = `0xA6 | 0x40` (ClrDataTog: start at DATA0) [M 22.1.1.1].
1. Set INTRTXE bit n.

OUT endpoint n:

1. INDEX = n.
1. RXFIFOSZ = SZ, RXFIFOADD = start / 8.
1. RXMAXP = MaxP.
1. RXCSRH = 0x00 (0x10 for a high-speed interrupt endpoint).
1. If RXCSRL bit 0 (RxPktRdy) is set, flush (`0x45 | 0x10`), twice if double-buffered.
1. Write RXCSRL = `0x45 | 0x80` (ClrDataTog) [M 22.1.2.1].
1. Set INTRRXE bit n.

Disable: clear the interrupt enable bit, flush if a packet is pending, and fail waiting transfers.

### 7.2 Sending a packet (IN)

1. Wait until TXCSRL bit 0 (TxPktRdy) = 0 and bit 1 (FIFONotEmpty) = 0 (single-buffered: the previous packet was ACKed). The TX interrupt for n signals this.
1. Write the packet (0..MaxP bytes) to FIFOn.
1. Write TXCSRL = `0xA6 | stall | 0x01`.
1. The packet is gone when TxPktRdy reads 0 again (TX interrupt).

Zero-length packet: step 3 with nothing loaded. Send one when the transfer's length is a non-zero multiple of MaxP and the protocol ends transfers with a short packet [M 22.1.1.2]. With TxPktRdy clear the core NAKs IN tokens and sets UnderRun; UnderRun is informational in bulk mode.

### 7.3 Receiving a packet (OUT)

1. Wait until RXCSRL bit 0 (RxPktRdy) = 1 (RX interrupt for n).
1. n = RXCOUNT. If n is larger than the caller's buffer, report an overflow but still drain or flush the packet.
1. Read n bytes from FIFOn.
1. Write RXCSRL = `0x44 | stall` (clears RxPktRdy). Until this write the core NAKs further OUT packets.

A packet with n < MaxP (including n = 0) ends a transfer, by the usual USB rule [M 22.1.2.2].

### 7.4 Stall and clear-stall

| Operation                  | IN endpoint (TXCSRL)                                        | OUT endpoint (RXCSRL)                           |
| -------------------------- | ----------------------------------------------------------- | ----------------------------------------------- |
| Set halt                   | `0xA6 \| 0x10`                                              | `0x45 \| 0x20`                                  |
| Is halted?                 | bit 4 (SendStall)                                           | bit 5 (SendStall)                               |
| STALL was sent (interrupt) | bit 5 set: write `0x86 \| 0x10` to clear it, keep SendStall | bit 6 set: write `0x05 \| 0x20`, keep SendStall |
| Clear halt (CLEAR_FEATURE) | `0xA6 \| 0x40` (SendStall off, ClrDataTog)                  | `0x45 \| 0x80`                                  |

Keep SendStall set until the halt is cleared: if the host missed the STALL it retries, and must be stalled again [M 22.1.1.2, 22.1.2.3]. Sending a STALL on an IN endpoint flushes its FIFO and clears TxPktRdy. Every halt clear resets the toggle to DATA0, as USB requires. SendStall has no effect on ISO endpoints.

### 7.5 Flush

FlushFIFO (TXCSRL bit 3, RXCSRL bit 4) discards one packet, clears the PktRdy bit, and (TX) raises an interrupt. Use it only while a packet is present (TxPktRdy/FIFONotEmpty or RxPktRdy set); otherwise it can corrupt data [M 3.3.8, 3.3.11]. A double-buffered FIFO may need two flushes.

### 7.6 Double buffering: avoid for now

With DPB = 1 the FIFO holds two packets: after the first TxPktRdy the core clears TxPktRdy at once so a second packet can be loaded, FIFONotEmpty tells how many slots are free, RX may hold a second packet that reappears after RxPktRdy is cleared, and flushes may need doing twice [M 8.4.1.2, 8.4.2.2]. Use DPB = 0 in the first driver; add it later for throughput.

### 7.7 Features not to use in the first driver

AutoSet, AutoClear, the MaxP multiplier (bits 15:11), DMA (DMAReqEnab, VEND0), ISO, FrcDataTog, the test modes.

## 8. Driver structure notes

- **INDEX is shared state.** Every access to 0x80-0x9F is "write INDEX, then access". Wrap each such sequence in a critical section, and keep the interrupt handler away from indexed registers (it reads only INTRUSB, INTRTX and INTRRX, which are not indexed). An alternative is to save and restore INDEX in the handler.
- **Read-to-clear status.** Only the interrupt handler reads the three status registers. It accumulates bits into atomics; tasks take bits from the atomics, never from the hardware.
- **No lost wakeups.** A waiting task registers its waker, then checks the hardware condition itself (CSR bits, under INDEX in a critical section), and only returns Pending if the condition is false. The CSR bits are the truth; the interrupt only says "look again".
- **Reset cancels everything.** A bus reset (or SetupEnd for EP0) must wake every waiter with an error.
- **embassy-usb mapping.** `Bus::enable` does init steps 1-10 and `Bus::poll` reports PowerDetected once (VBUS is forced), then Reset, Suspend and Resume. Connecting (step 11) is the last action of `enable`. The control pipe follows section 6: `setup()` returns the 8 bytes without writing CSR0L. `data_out(first, last)`, `data_in(first, last)`, `accept()` and `reject()` each make the CSR0L write from table 6.2, 6.3 or 6.5. `accept_set_address(a)` is 6.4. `endpoint_set_enabled`, `endpoint_set_stalled` and `endpoint_is_stalled` map to 7.1 and 7.4.

## 9. Pitfalls stated in the guide

1. INTRTX, INTRRX and INTRUSB clear on read [M 3.2.3, 3.2.4, 3.2.7].
1. Reading POWER after Suspend: SuspendMode clears when INTRUSB is read [M 3.2.2].
1. Write INDEX before touching the indexed registers [M 3.2.10]. Unconfigured endpoints' registers behave undefined [M 3.3].
1. CSR0 RxPktRdy is cleared only through ServicedRxPktRdy, and SetupEnd only through ServicedSetupEnd [M 3.3.1].
1. In the EP0 routine, check SentStall and SetupEnd before anything else [M 21.1.5].
1. FlushFIFO only while a packet is present; twice when double-buffered [M 3.3.2, 3.3.8, 3.3.11].
1. MaxP must match wMaxPacketSize; MaxP must not exceed the FIFO (nor half of it with double buffering); TXMAXP must not change while the FIFO holds data, and the FIFO must be flushed after changing it [M 3.3.7, 8.4.1].
1. All accesses of one packet to a FIFO port have the same width; multi-packet bursts are not allowed [M 3.4].
1. A bus reset turns all endpoint interrupt enables back on and clears FADDR and the CSRs [M 9.1].
1. Resume signalling must be ended by software after 10 ms (2-15 ms); a CPU-started resume raises no Resume interrupt [M 3.2.2, 10.1].
1. Clearing DEVCTL.Session while not suspended is undefined [M 3.2.12].
1. Set only one TESTMODE bit at a time [M 3.2.11].
1. Leave SendStall set after SentStall until the halt is cleared, then set ClrDataTog [M 22.1.1.2, 22.1.2.3].
1. HSEnab is 1 after reset: clear it for full speed [M 3.2.2].
1. With EnableSuspendM set, a bus suspend suspends the PHY and the clocks may stop; restart CLK before touching the core on resume [M 10.1].
1. DMAReqMode must not be cleared before or together with DMAReqEnab [M 3.3.9].
1. Dynamic FIFOs: firmware must keep active FIFOs from overlapping; EP0's 64 bytes at 0 are fixed [M 19].

Allwinner-specific (from the measurements, not the guide):

1. Without ISCR forcing ID high (and VBUS valid, unless VBUS sensing is wired), the core does not become a B-device peripheral.
1. A register dump that reads 0x44 or 0x4C (as `musb-probe` does) clears FEL's pending interrupts; dumping 0x00-0x3F would also drain FIFO data.

## 10. Open questions and how to settle them

Numbered for reference from the text above.

1. **Where is FADDR?** _Answered (2026-12-07): byte 0x98 with INDEX = 0. Writing the address there after SET_ADDRESS's status stage (6.4), Windows went on to configure the device._ Candidate: byte 0x98 with INDEX = 0 (read 0x05 under FEL; 0 for other indexes, so it may be an indexed register, perhaps a multipoint address register, rather than FADDR).
   - Under FEL: unplug and replug to get a new address; read 0x98 (INDEX = 0) and compare with the address the PC shows (Linux: `lsusb` device number; Windows: USBView "Device Address"). If it tracks, it is the address.
   - In our driver: after SET_ADDRESS, write the candidate (6.4). Right: the host continues with GET_DESCRIPTOR and SET_CONFIGURATION. Wrong: the host reports that the device does not accept the address.
   - Check indexing: write 0x98 with INDEX = 1, read back with INDEX = 0 and 1.
1. **Where are the FIFO ports?** _Answered for byte access (2026-12-07): 0x00 + 4n; SETUP reads, descriptors and bulk transfers of 1-4096 bytes all came through intact. 32-bit words plus trailing bytes also work (2026-12-07, at high speed)._ Candidate 0x00 + 4n (A20 dump, section 3.3). Test: on the first EP0 interrupt after connect, read COUNT0 (expect 8) and 8 bytes from 0x00. The first SETUP from any host is GET_DESCRIPTOR(device): `80 06 00 01 00 00 xx 00`. Then confirm IN: the host must receive the device descriptor. Then confirm 32-bit access: read the same SETUP as two words and compare.
1. **Where is TESTMODE?** Not needed for a device driver, except for high-speed compliance test modes. Leave open.
1. **Where are CONFIGDATA, EPINFO and RAMINFO on H616?** Read 0xC0-0xCF after the controller reset (init step 2). Expect DynFIFO = 1 in CONFIGDATA, 0x55 in EPINFO, and RAMINFO bits 3:0 = log2 of the RAM's 32-bit word count. If 0xC0-0xCF reads zero, try 0x78-0x7F. Also: after reset INTRTXE/INTRRXE read 0x003F/0x003E if there are 5 endpoint pairs.
1. **What does a bus reset clear?** Configure an endpoint, let the host reset the bus (re-plug or a host-side port reset), then read TXMAXP, RXMAXP, TXCSRH, the FIFO registers and INTRTXE/INTRRXE.
1. **Port registers 0x404-0x424 after a cold boot.** Boot from a card (no FEL) and dump base+0x400-0x47F. If any of 0x410-0x424 differ from FEL's (0x22, 0x0234_38E4, 0x1, 0x8), first try the driver as is; if the host sees nothing on connect, write FEL's values before connecting. (0x420 = 1 could, for example, select which controller drives the PHY.)
1. **VEND0.** FEL uses 0 with CPU FIFO access. Keep 0; only if FIFO data looks wrong, try 1.
1. **Byte 0x4D (0x03 under FEL) and byte 0x7E (0x02).** Unknown; not needed. Record their values after reset and during operation.
1. **Status IN before DataEnd in an OUT data stage.** Delay the `0x48` write after the last OUT packet by a few ms on purpose: watch whether the host's status IN is NAKed (transfer completes) or whether SetupEnd fires. Tells whether accept/reject may be deferred.
1. **TXCSRH.Mode with both directions on one endpoint number.** Enable IN and OUT on EP1 together, Mode = 1, and run traffic both ways. If OUT stops working, keep distinct numbers.
1. **Forced VBUS versus FEL's VBUS_VALID_SRC = 11 without forcing.** FEL saw merged VBUS = 1 without forcing. If unplug detection is wanted, try FEL's setting and see whether DEVCTL.VBus and the Discon interrupt follow the cable.
1. **Endpoint count.** EPINFO, or INTRTXE/INTRRXE right after reset (question 4).

## Sources

- Mentor Graphics, "MUSBMHDRC Product Specification and Programming Guide", 5/25/2007, PSPG 40161.003-FC. Sections used: 3 (registers), 8.2, 8.4 (peripheral operation), 9.1, 10.1, 12.2, 13, 14, 15, 18, 19, 21.1, 22.1, 23.1, 26.1, 26.2.
- linux-sunxi wiki, [USB OTG Controller Register Guide](https://linux-sunxi.org/USB_OTG_Controller_Register_Guide), oldid 24915 (CC-BY).
- Register dump of an H616 board under FEL, taken with `firmware/src/bin/musb-probe.rs`, and the H616 user manual for the CCU bits and the interrupt number.
