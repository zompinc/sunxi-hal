//! WPA2-PSK for an access point: the pairwise master key from a passphrase,
//! the 4-way handshake that gives each station its keys, and the group key
//! it hands out. Written from IEEE 802.11-2020 (sections 12.7.1 - 12.7.6);
//! nothing here touches hardware, so it is tested on the host.
//!
//! The firmware does not run the handshake for an AP (docs/uwe5622-protocol.md
//! section 11.7): the host sends EAPOL messages 1 and 3, checks 2 and 4, and
//! installs the keys with the `KEY` command.

use aes_kw::{KeyInit as _, KwAes128};
use hmac::{Hmac, Mac as _};
use sha1::Sha1;

type HmacSha1 = Hmac<Sha1>;

/// The RSN element this AP advertises in its beacon and in message 3:
/// version 1, CCMP group and pairwise ciphers, PSK key management, no
/// capabilities.
pub const RSN_ELEMENT: [u8; 22] = [
    48, 20, // element ID, length
    1, 0, // version
    0x00, 0x0F, 0xAC, 4, // group cipher: CCMP
    1, 0, 0x00, 0x0F, 0xAC, 4, // one pairwise cipher: CCMP
    1, 0, 0x00, 0x0F, 0xAC, 2, // one AKM: PSK
    0, 0, // RSN capabilities
];

/// `EtherType` of EAPOL frames.
pub const ETHERTYPE_EAPOL: u16 = 0x888E;

/// The longest EAPOL frame [`Handshake`] writes, with its Ethernet header.
pub const MAX_EAPOL: usize = 256;

/// Rounds of PBKDF2 for the PSK (IEEE 802.11 J.4).
const PSK_ROUNDS: u32 = 4096;

/// How often a message is sent before the handshake gives up.
pub const TRIES: u8 = 4;

/// The pairwise master key for `passphrase` (8 - 63 characters) on `ssid`:
/// PBKDF2-HMAC-SHA1 with 4096 rounds. Calls `progress` every 256 rounds:
/// it takes a while (about 2 s on the H618), so a program can feed its
/// watchdog. [`PmkJob`] does the same work in steps, for async code.
#[must_use]
pub fn pmk(passphrase: &[u8], ssid: &[u8], mut progress: impl FnMut()) -> [u8; 32] {
    let mut job = PmkJob::new(passphrase, ssid);
    loop {
        if let Some(pmk) = job.step(256) {
            return pmk;
        }
        progress();
    }
}

/// [`pmk`] in steps: each [`step`](Self::step) runs some of the 8192
/// HMAC-SHA1 rounds, so an async task can yield between them.
pub struct PmkJob {
    key: HmacSha1,
    ssid_block: [u8; 36],
    ssid_len: usize,
    /// The block being computed (0 or 1), the last U and the running XOR.
    block: usize,
    round: u32,
    u: [u8; 20],
    t: [u8; 20],
    out: [u8; 40],
}

impl PmkJob {
    /// Starts deriving the key for `passphrase` on `ssid` (at most 32
    /// bytes).
    ///
    /// # Panics
    ///
    /// If `ssid` is longer than 32 bytes. Never otherwise: HMAC takes a key
    /// of any length.
    #[must_use]
    pub fn new(passphrase: &[u8], ssid: &[u8]) -> Self {
        assert!(ssid.len() <= 32, "an SSID is at most 32 bytes");
        let mut ssid_block = [0u8; 36];
        ssid_block[..ssid.len()].copy_from_slice(ssid);
        Self {
            key: HmacSha1::new_from_slice(passphrase).expect("HMAC takes any key length"),
            ssid_block,
            ssid_len: ssid.len(),
            block: 0,
            round: 0,
            u: [0; 20],
            t: [0; 20],
            out: [0; 40],
        }
    }

    /// Runs up to `rounds` rounds; the key once all are done.
    pub fn step(&mut self, rounds: u32) -> Option<[u8; 32]> {
        for _ in 0..rounds {
            if self.block == 2 {
                break;
            }
            if self.round == 0 {
                #[expect(clippy::cast_possible_truncation, reason = "2 blocks")]
                let index = (self.block as u32 + 1).to_be_bytes();
                self.u = self
                    .key
                    .clone()
                    .chain_update(&self.ssid_block[..self.ssid_len])
                    .chain_update(index)
                    .finalize()
                    .into_bytes()
                    .into();
                self.t = self.u;
            } else {
                self.u = self
                    .key
                    .clone()
                    .chain_update(self.u)
                    .finalize()
                    .into_bytes()
                    .into();
                for (t, u) in self.t.iter_mut().zip(self.u) {
                    *t ^= u;
                }
            }
            self.round += 1;
            if self.round == PSK_ROUNDS {
                self.out[20 * self.block..][..20].copy_from_slice(&self.t);
                self.block += 1;
                self.round = 0;
            }
        }
        (self.block == 2).then(|| {
            let mut pmk = [0u8; 32];
            pmk.copy_from_slice(&self.out[..32]);
            pmk
        })
    }
}

/// IEEE 802.11's PRF: HMAC-SHA1 of `label`, a zero byte, `data` and a
/// counter byte, repeated until `out` is full.
fn prf(key: &[u8], label: &[u8], data: &[&[u8]], out: &mut [u8]) {
    let mac = HmacSha1::new_from_slice(key).expect("HMAC takes any key length");
    for (i, chunk) in out.chunks_mut(20).enumerate() {
        let mut m = mac.clone().chain_update(label).chain_update([0]);
        for d in data {
            m = m.chain_update(d);
        }
        #[expect(clippy::cast_possible_truncation, reason = "a few blocks")]
        let block: [u8; 20] = m.chain_update([i as u8]).finalize().into_bytes().into();
        chunk.copy_from_slice(&block[..chunk.len()]);
    }
}

/// Random numbers for nonces and the group key: IEEE 802.11's suggested
/// counter (section 12.7.5), a PRF of a secret and a count.
///
/// The H618 has a hardware random number generator in its crypto engine,
/// which this crate does not drive yet, so the secret comes from what the
/// program mixes in: timer readings around events whose timing varies
/// (the firmware boot, stations joining) and the MAC address. That is
/// enough to keep nonces from repeating, not a cryptographic source.
pub struct Rng {
    key: [u8; 32],
    count: u64,
}

impl Rng {
    /// A generator seeded with `seed`.
    #[must_use]
    pub fn new(seed: &[u8]) -> Self {
        let mut rng = Self {
            key: [0; 32],
            count: 0,
        };
        rng.mix(seed);
        rng
    }

    /// Mixes `data` into the secret.
    pub fn mix(&mut self, data: &[u8]) {
        let old = self.key;
        prf(&old, b"Mix", &[data], &mut self.key);
    }

    /// 32 bytes, different on every call.
    pub fn generate(&mut self) -> [u8; 32] {
        let mut out = [0u8; 32];
        prf(
            &self.key,
            b"Init Counter",
            &[&self.count.to_le_bytes()],
            &mut out,
        );
        self.count += 1;
        out
    }
}

/// The group key every station gets in message 3.
#[derive(Clone, Copy)]
pub struct GroupKey {
    /// Key index, 1 - 3.
    pub index: u8,
    /// The CCMP temporal key.
    pub key: [u8; 16],
}

/// What [`Handshake::receive`] and [`Handshake::resend`] want done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Nothing: the frame was not for this handshake, or was a repeat.
    Nothing,
    /// Send the EAPOL frame of this length that was written to `out`.
    Send(usize),
    /// The handshake is done: install this pairwise CCMP key for the
    /// station.
    Install([u8; 16]),
    /// The handshake failed (a message too often unanswered, or the
    /// station's RSN element does not match its association): remove the
    /// station.
    Fail,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Message 1 sent; waiting for 2.
    Sent1,
    /// Message 3 sent; waiting for 4.
    Sent3,
    Done,
    Failed,
}

/// Key Information bits (IEEE 802.11 figure 12-33).
mod info {
    /// Key descriptor version 2: HMAC-SHA1 MIC, AES key wrap.
    pub const VERSION_2: u16 = 2;
    pub const PAIRWISE: u16 = 1 << 3;
    pub const INSTALL: u16 = 1 << 6;
    pub const ACK: u16 = 1 << 7;
    pub const MIC: u16 = 1 << 8;
    pub const SECURE: u16 = 1 << 9;
    pub const ENCRYPTED: u16 = 1 << 12;
}

/// Offsets in an EAPOL-Key frame, counted from the EAPOL header (after the
/// Ethernet header).
mod at {
    pub const INFO: usize = 5;
    pub const REPLAY: usize = 9;
    pub const NONCE: usize = 17;
    pub const MIC: usize = 81;
    pub const DATA_LEN: usize = 97;
    pub const DATA: usize = 99;
}

/// The 4-way handshake with one station, from the authenticator's side.
pub struct Handshake {
    aa: [u8; 6],
    spa: [u8; 6],
    anonce: [u8; 32],
    /// The replay counter of the last message sent.
    replay: u64,
    state: State,
    tries: u8,
    /// KCK, KEK and TK, once message 2 has arrived.
    ptk: [u8; 48],
    /// The RSN element from the station's association request.
    rsn: [u8; 64],
    rsn_len: usize,
}

impl Handshake {
    /// A handshake between the AP `aa` and the station `spa`, whose
    /// association request carried `ies`. `None` if those have no RSN
    /// element for CCMP with PSK.
    #[must_use]
    pub fn new(aa: [u8; 6], spa: [u8; 6], ies: &[u8], anonce: [u8; 32]) -> Option<Self> {
        let rsn = find_rsn(ies)?;
        if !rsn_ok(rsn) {
            return None;
        }
        let mut copy = [0u8; 64];
        copy[..rsn.len()].copy_from_slice(rsn);
        Some(Self {
            aa,
            spa,
            anonce,
            replay: 0,
            state: State::Sent1,
            tries: 0,
            ptk: [0; 48],
            rsn: copy,
            rsn_len: rsn.len(),
        })
    }

    /// The station's MAC address.
    #[must_use]
    pub fn station(&self) -> [u8; 6] {
        self.spa
    }

    /// Whether the station has its keys.
    #[must_use]
    pub fn done(&self) -> bool {
        self.state == State::Done
    }

    /// Writes message 1 (or message 3, if message 2 already arrived) again
    /// with a new replay counter, and counts the try. [`Step::Fail`] once
    /// it has gone out [`TRIES`] times; [`Step::Nothing`] once done.
    pub fn resend(&mut self, group: &GroupKey, out: &mut [u8; MAX_EAPOL]) -> Step {
        match self.state {
            State::Done | State::Failed => Step::Nothing,
            _ if self.tries >= TRIES => {
                self.state = State::Failed;
                Step::Fail
            }
            State::Sent1 => {
                self.tries += 1;
                Step::Send(self.message1(out))
            }
            State::Sent3 => {
                self.tries += 1;
                Step::Send(self.message3(group, out))
            }
        }
    }

    /// Handles an EAPOL `frame` (with its Ethernet header) from the station,
    /// using the network's `pmk`.
    pub fn receive(
        &mut self,
        frame: &[u8],
        pmk: &[u8; 32],
        group: &GroupKey,
        out: &mut [u8; MAX_EAPOL],
    ) -> Step {
        let Some(eapol) = key_frame(frame) else {
            return Step::Nothing;
        };
        let key_info = u16::from_be_bytes([eapol[at::INFO], eapol[at::INFO + 1]]);
        let replay = u64::from_be_bytes(
            eapol[at::REPLAY..at::REPLAY + 8]
                .try_into()
                .unwrap_or([0; 8]),
        );
        if frame[6..12] != self.spa
            || key_info & (info::MIC | info::PAIRWISE) != info::MIC | info::PAIRWISE
            || key_info & info::ACK != 0
            || replay != self.replay
        {
            return Step::Nothing;
        }
        match self.state {
            State::Sent1 if key_info & info::SECURE == 0 => {
                let mut snonce = [0u8; 32];
                snonce.copy_from_slice(&eapol[at::NONCE..at::NONCE + 32]);
                let ptk = derive_ptk(pmk, self.aa, self.spa, &self.anonce, &snonce);
                // A wrong passphrase shows as a bad MIC: wait for the next
                // try, as message 1 is sent again.
                if !mic_ok(&ptk[..16], eapol) {
                    return Step::Nothing;
                }
                let data_len = usize::from(u16::from_be_bytes([
                    eapol[at::DATA_LEN],
                    eapol[at::DATA_LEN + 1],
                ]));
                let data = &eapol[at::DATA..at::DATA + data_len];
                if find_rsn(data) != Some(&self.rsn[..self.rsn_len]) {
                    self.state = State::Failed;
                    return Step::Fail;
                }
                self.ptk = ptk;
                self.state = State::Sent3;
                self.tries = 1;
                Step::Send(self.message3(group, out))
            }
            State::Sent3 if key_info & info::SECURE != 0 => {
                if !mic_ok(&self.ptk[..16], eapol) {
                    return Step::Nothing;
                }
                self.state = State::Done;
                let mut tk = [0u8; 16];
                tk.copy_from_slice(&self.ptk[32..48]);
                Step::Install(tk)
            }
            _ => Step::Nothing,
        }
    }

    /// Writes message 1: the `ANonce`, no MIC.
    fn message1(&mut self, out: &mut [u8; MAX_EAPOL]) -> usize {
        self.replay += 1;
        self.key_frame(out, info::VERSION_2 | info::PAIRWISE | info::ACK, &[], None)
    }

    /// Writes message 3: the `ANonce` again, the AP's RSN element and the
    /// group key, wrapped with the KEK, and a MIC.
    fn message3(&mut self, group: &GroupKey, out: &mut [u8; MAX_EAPOL]) -> usize {
        self.replay += 1;
        // RSN element, then the GTK KDE (IEEE 802.11 table 12-10): vendor
        // element of OUI 00-0F-AC type 1, key ID, reserved, the key.
        let mut data = [0u8; 48];
        data[..22].copy_from_slice(&RSN_ELEMENT);
        data[22..30].copy_from_slice(&[0xDD, 22, 0x00, 0x0F, 0xAC, 1, group.index & 3, 0]);
        data[30..46].copy_from_slice(&group.key);
        // Padding to a multiple of 8: 0xDD, then zeros.
        data[46] = 0xDD;
        let mut wrapped = [0u8; 56];
        let mut kek = [0u8; 16];
        kek.copy_from_slice(&self.ptk[16..32]);
        KwAes128::new(&kek.into())
            .wrap_key(&data, &mut wrapped)
            .expect("48 bytes wrap into 56");
        self.key_frame(
            out,
            info::VERSION_2
                | info::PAIRWISE
                | info::INSTALL
                | info::ACK
                | info::MIC
                | info::SECURE
                | info::ENCRYPTED,
            &wrapped,
            Some(16),
        )
    }

    /// Writes an EAPOL-Key frame to the station with the Ethernet header,
    /// and the MIC with the KCK when `info` asks for one. `key_len` is the
    /// Key Length field (the pairwise cipher's key length in message 3).
    fn key_frame(
        &self,
        out: &mut [u8; MAX_EAPOL],
        key_info: u16,
        data: &[u8],
        key_len: Option<u16>,
    ) -> usize {
        out.fill(0);
        out[..6].copy_from_slice(&self.spa);
        out[6..12].copy_from_slice(&self.aa);
        out[12..14].copy_from_slice(&ETHERTYPE_EAPOL.to_be_bytes());
        let e = &mut out[14..];
        #[expect(clippy::cast_possible_truncation, reason = "at most 56 bytes")]
        let data_len = data.len() as u16;
        // 802.1X-2004 header: version 2, type 3 (Key), body length.
        e[0] = 2;
        e[1] = 3;
        e[2..4].copy_from_slice(&(95 + data_len).to_be_bytes());
        // Descriptor type 2: RSN.
        e[4] = 2;
        e[at::INFO..at::INFO + 2].copy_from_slice(&key_info.to_be_bytes());
        e[7..9].copy_from_slice(&key_len.unwrap_or(16).to_be_bytes());
        e[at::REPLAY..at::REPLAY + 8].copy_from_slice(&self.replay.to_be_bytes());
        e[at::NONCE..at::NONCE + 32].copy_from_slice(&self.anonce);
        e[at::DATA_LEN..at::DATA_LEN + 2].copy_from_slice(&data_len.to_be_bytes());
        e[at::DATA..at::DATA + data.len()].copy_from_slice(data);
        let len = at::DATA + data.len();
        if key_info & info::MIC != 0 {
            let mic = mic(&self.ptk[..16], &e[..len]);
            e[at::MIC..at::MIC + 16].copy_from_slice(&mic);
        }
        14 + len
    }
}

/// The EAPOL-Key part of an Ethernet `frame` (from the EAPOL header to the
/// end of the body), if it is an RSN EAPOL-Key frame.
fn key_frame(frame: &[u8]) -> Option<&[u8]> {
    if frame.len() < 14 + at::DATA
        || frame[12..14] != ETHERTYPE_EAPOL.to_be_bytes()
        || frame[15] != 3
        || frame[18] != 2
    {
        return None;
    }
    let body = usize::from(u16::from_be_bytes([frame[16], frame[17]]));
    let eapol = frame.get(14..14 + 4 + body)?;
    let data_len = usize::from(u16::from_be_bytes([
        eapol[at::DATA_LEN],
        eapol[at::DATA_LEN + 1],
    ]));
    (eapol.len() >= at::DATA + data_len).then_some(eapol)
}

/// The first 16 bytes of HMAC-SHA1 with `kck` over `eapol` with its MIC
/// field zero.
fn mic(kck: &[u8], eapol: &[u8]) -> [u8; 16] {
    let digest: [u8; 20] = HmacSha1::new_from_slice(kck)
        .expect("HMAC takes any key length")
        .chain_update(&eapol[..at::MIC])
        .chain_update([0u8; 16])
        .chain_update(&eapol[at::MIC + 16..])
        .finalize()
        .into_bytes()
        .into();
    let mut out = [0u8; 16];
    out.copy_from_slice(&digest[..16]);
    out
}

/// Whether `eapol`'s MIC is right for `kck`, compared in constant time.
fn mic_ok(kck: &[u8], eapol: &[u8]) -> bool {
    let want = mic(kck, eapol);
    want.iter()
        .zip(&eapol[at::MIC..at::MIC + 16])
        .fold(0, |acc, (a, b)| acc | (a ^ b))
        == 0
}

/// The PTK (KCK, KEK, TK; 48 bytes for CCMP): PRF-384 of the PMK over
/// both addresses and both nonces, each pair smaller first.
fn derive_ptk(
    pmk: &[u8; 32],
    aa: [u8; 6],
    spa: [u8; 6],
    anonce: &[u8; 32],
    snonce: &[u8; 32],
) -> [u8; 48] {
    let (a1, a2) = if aa < spa { (aa, spa) } else { (spa, aa) };
    let (n1, n2) = if anonce < snonce {
        (anonce, snonce)
    } else {
        (snonce, anonce)
    };
    let mut ptk = [0u8; 48];
    prf(
        pmk,
        b"Pairwise key expansion",
        &[&a1, &a2, n1, n2],
        &mut ptk,
    );
    ptk
}

/// The RSN element (ID 48) among `ies`, with its header.
fn find_rsn(mut ies: &[u8]) -> Option<&[u8]> {
    while let [id, len, ..] = *ies {
        let end = 2 + usize::from(len);
        let element = ies.get(..end)?;
        if id == 48 {
            return Some(element);
        }
        ies = &ies[end..];
    }
    None
}

/// Whether an RSN element offers what this AP does: CCMP among the
/// pairwise ciphers and PSK among the key management suites.
fn rsn_ok(rsn: &[u8]) -> bool {
    const CCMP: [u8; 4] = [0x00, 0x0F, 0xAC, 4];
    const PSK: [u8; 4] = [0x00, 0x0F, 0xAC, 2];
    let suites = |at: usize| -> Option<(&[u8], usize)> {
        let count = usize::from(u16::from_le_bytes([*rsn.get(at)?, *rsn.get(at + 1)?]));
        let list = rsn.get(at + 2..at + 2 + 4 * count)?;
        Some((list, at + 2 + 4 * count))
    };
    // Header, version, group cipher.
    let Some((pairwise, next)) = suites(8) else {
        return false;
    };
    let Some((akm, _)) = suites(next) else {
        return false;
    };
    pairwise.chunks(4).any(|s| s == CCMP) && akm.chunks(4).any(|s| s == PSK)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> [u8; 32] {
        let mut out = [0u8; 32];
        for (i, b) in out.iter_mut().enumerate() {
            *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap();
        }
        out
    }

    /// IEEE 802.11-2020 J.4.2, test vector 1.
    #[test]
    fn psk_vector() {
        let pmk = pmk(b"password", b"IEEE", || {});
        assert_eq!(
            pmk,
            hex("f42c6fc52df0ebef9ebb4b90b38a5f902e83fe1b135a70e23aed762e9710a12e")
        );
    }

    /// IEEE 802.11-2020 J.3.2, test case 1 (PRF-512, first 32 bytes).
    #[test]
    fn prf_vector() {
        let mut out = [0u8; 64];
        prf(&[0x0B; 20], b"prefix", &[b"Hi There"], &mut out);
        assert_eq!(
            out[..32],
            hex("bcd4c650b30b9684951829e0d75f9d54b862175ed9f00606e17d8da35402ffee")
        );
    }

    #[test]
    fn rsn_element_is_ours() {
        assert!(rsn_ok(&RSN_ELEMENT));
        assert_eq!(find_rsn(&[0, 2, b'a', b'b', 48, 20, 1]), None);
        let mut ies = [0u8; 26];
        ies[..4].copy_from_slice(&[0, 2, b'a', b'b']);
        ies[4..].copy_from_slice(&RSN_ELEMENT);
        assert_eq!(find_rsn(&ies), Some(&RSN_ELEMENT[..]));
    }

    /// A supplicant's side of the handshake, enough to answer messages 1
    /// and 3 the way a phone does.
    fn answer(
        pmk: &[u8; 32],
        msg: &[u8],
        snonce: &[u8; 32],
        ptk: &mut [u8; 48],
        secure: bool,
    ) -> [u8; MAX_EAPOL] {
        let eapol = key_frame(msg).unwrap();
        let mut aa = [0u8; 6];
        aa.copy_from_slice(&msg[6..12]);
        let mut spa = [0u8; 6];
        spa.copy_from_slice(&msg[..6]);
        let mut anonce = [0u8; 32];
        anonce.copy_from_slice(&eapol[at::NONCE..at::NONCE + 32]);
        if !secure {
            *ptk = derive_ptk(pmk, aa, spa, &anonce, snonce);
        }
        let mut out = [0u8; MAX_EAPOL];
        out[..6].copy_from_slice(&aa);
        out[6..12].copy_from_slice(&spa);
        out[12..14].copy_from_slice(&ETHERTYPE_EAPOL.to_be_bytes());
        let data: &[u8] = if secure { &[] } else { &RSN_ELEMENT };
        let e = &mut out[14..];
        e[..2].copy_from_slice(&[1, 3]);
        e[2..4].copy_from_slice(&(95 + u16::try_from(data.len()).unwrap()).to_be_bytes());
        e[4] = 2;
        let mut key_info = info::VERSION_2 | info::PAIRWISE | info::MIC;
        if secure {
            key_info |= info::SECURE;
        }
        e[at::INFO..at::INFO + 2].copy_from_slice(&key_info.to_be_bytes());
        e[at::REPLAY..at::REPLAY + 8].copy_from_slice(&eapol[at::REPLAY..at::REPLAY + 8]);
        if !secure {
            e[at::NONCE..at::NONCE + 32].copy_from_slice(snonce);
        }
        e[at::DATA_LEN..at::DATA_LEN + 2]
            .copy_from_slice(&(u16::try_from(data.len()).unwrap()).to_be_bytes());
        e[at::DATA..at::DATA + data.len()].copy_from_slice(data);
        let len = at::DATA + data.len();
        let m = mic(&ptk[..16], &e[..len]);
        e[at::MIC..at::MIC + 16].copy_from_slice(&m);
        out
    }

    #[test]
    fn four_way_handshake() {
        let aa = [0x60, 0xF9, 0x1C, 0x4A, 0xBB, 0xFA];
        let spa = [0x72, 0x2C, 0xA5, 0x45, 0xE5, 0xC4];
        let pmk = pmk(b"sunxi-hal-wpa2", b"sunxi-hal", || {});
        let group = GroupKey {
            index: 1,
            key: [0x5A; 16],
        };
        let mut rng = Rng::new(b"test");
        let mut hs = Handshake::new(aa, spa, &RSN_ELEMENT, rng.generate()).unwrap();
        let mut msg = [0u8; MAX_EAPOL];
        let Step::Send(n1) = hs.resend(&group, &mut msg) else {
            panic!("message 1")
        };
        assert_eq!(n1, 14 + 99);

        let snonce = rng.generate();
        let mut ptk = [0u8; 48];
        let m2 = answer(&pmk, &msg[..n1], &snonce, &mut ptk, false);
        // A wrong passphrase gives a bad MIC, which is ignored.
        let wrong = super::pmk(b"wrong-passphrase", b"sunxi-hal", || {});
        let mut bad_ptk = [0u8; 48];
        let bad = answer(&wrong, &msg[..n1], &snonce, &mut bad_ptk, false);
        assert_eq!(
            hs.receive(&bad[..14 + 99 + 22], &pmk, &group, &mut msg),
            Step::Nothing
        );

        let Step::Send(n3) = hs.receive(&m2[..14 + 99 + 22], &pmk, &group, &mut msg) else {
            panic!("message 3")
        };
        // Message 3: MIC right for the KCK, and the key data unwraps with
        // the KEK to our RSN element and the group key.
        let e3 = key_frame(&msg[..n3]).unwrap();
        assert!(mic_ok(&ptk[..16], e3));
        let mut kek = [0u8; 16];
        kek.copy_from_slice(&ptk[16..32]);
        let mut plain = [0u8; 48];
        KwAes128::new(&kek.into())
            .unwrap_key(&e3[at::DATA..], &mut plain)
            .unwrap();
        assert_eq!(plain[..22], RSN_ELEMENT);
        assert_eq!(plain[30..46], group.key);

        let m4 = answer(&pmk, &msg[..n3], &snonce, &mut ptk, true);
        let Step::Install(tk) = hs.receive(&m4[..14 + 99], &pmk, &group, &mut msg) else {
            panic!("message 4")
        };
        assert_eq!(tk, ptk[32..48]);
        assert!(hs.done());
    }

    #[test]
    fn gives_up_after_tries() {
        let group = GroupKey {
            index: 1,
            key: [0; 16],
        };
        let mut hs = Handshake::new([1; 6], [2; 6], &RSN_ELEMENT, [0; 32]).unwrap();
        let mut msg = [0u8; MAX_EAPOL];
        for _ in 0..TRIES {
            assert!(matches!(hs.resend(&group, &mut msg), Step::Send(_)));
        }
        assert_eq!(hs.resend(&group, &mut msg), Step::Fail);
    }
}
