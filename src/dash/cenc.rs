//! Decrypting samples protected with a key the stream itself supplies (ClearKey):
//! the two schemes of the Common Encryption standard.
use super::mp4::{Protection, Sample};
use aes::cipher::{generic_array::GenericArray, BlockDecrypt, BlockEncrypt, KeyInit};
use aes::Aes128;

/// Counter mode ("cenc"): the encrypted stretches of a sample form one run under one counter.
fn counter(key: &Aes128, iv: &[u8], data: &mut [u8], parts: &[(u32, u32)]) {
    let mut block = [0u8; 16];
    block[..iv.len().min(16)].copy_from_slice(&iv[..iv.len().min(16)]);
    let (mut stream, mut used) = ([0u8; 16], 16);
    let mut crypt = |bytes: &mut [u8]| {
        for b in bytes {
            if used == 16 {
                let mut out = GenericArray::clone_from_slice(&block);
                key.encrypt_block(&mut out);
                stream.copy_from_slice(&out);
                used = 0;
                // The counter is the block read as one big number.
                for i in (0..16).rev() {
                    block[i] = block[i].wrapping_add(1);
                    if block[i] != 0 {
                        break;
                    }
                }
            }
            *b ^= stream[used];
            used += 1;
        }
    };
    if parts.is_empty() {
        return crypt(data);
    }
    let mut at = 0usize;
    for (clear, enc) in parts {
        at += *clear as usize;
        let end = (at + *enc as usize).min(data.len());
        if at >= end {
            break;
        }
        crypt(&mut data[at..end]);
        at = end;
    }
}

/// Chained blocks in a pattern ("cbcs"): in each encrypted stretch `crypt` blocks are encrypted, `skip`
/// left clear, over and over; the chain starts afresh at every stretch; a part block at the end is clear.
fn pattern(key: &Aes128, iv: &[u8], data: &mut [u8], parts: &[(u32, u32)], crypt: u8, skip: u8) {
    let run = |bytes: &mut [u8]| {
        let mut chain = [0u8; 16];
        chain[..iv.len().min(16)].copy_from_slice(&iv[..iv.len().min(16)]);
        let (crypt, skip) = if crypt == 0 { (usize::MAX, 0) } else { (crypt as usize, skip as usize) };
        let mut n = 0usize;
        for chunk in bytes.chunks_exact_mut(16) {
            if n % (crypt.saturating_add(skip)).max(1) < crypt {
                let was: [u8; 16] = (&*chunk).try_into().unwrap();
                let mut out = GenericArray::clone_from_slice(chunk);
                key.decrypt_block(&mut out);
                for i in 0..16 {
                    chunk[i] = out[i] ^ chain[i];
                }
                chain = was;
            }
            n += 1;
        }
    };
    if parts.is_empty() {
        return run(data);
    }
    let mut at = 0usize;
    for (clear, enc) in parts {
        at += *clear as usize;
        let end = (at + *enc as usize).min(data.len());
        if at >= end {
            break;
        }
        run(&mut data[at..end]);
        at = end;
    }
}

/// Decrypts every listed sample of a piece in place.
pub fn decrypt(piece: &mut [u8], samples: &[Sample], p: &Protection, key: &[u8; 16]) {
    let key = Aes128::new(GenericArray::from_slice(key));
    for s in samples.iter().filter(|s| s.locked) {
        let Some(data) = piece.get_mut(s.at..s.at + s.len) else { continue };
        let iv = if s.iv.is_empty() { &p.constant_iv } else { &s.iv };
        if &p.scheme == b"cbcs" || &p.scheme == b"cbc1" {
            pattern(&key, iv, data, &s.parts, if &p.scheme == b"cbcs" { p.crypt } else { 0 }, p.skip);
        } else {
            counter(&key, iv, data, &s.parts);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
    }

    /// The counter-mode example of the AES standard's own paper (NIST SP 800-38A, F.5.1).
    #[test]
    fn counter_mode_matches_the_standards_example() {
        let key: [u8; 16] = hex("2b7e151628aed2a6abf7158809cf4f3c").try_into().unwrap();
        let mut data = hex("874d6191b620e3261bef6864990db6ce9806f66b7970fdff8617187bb9fffdff");
        let p = Protection { scheme: *b"cenc", iv_size: 16, ..Protection::default() };
        let sample = Sample { at: 0, len: 32, iv: hex("f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff"), parts: Vec::new(), locked: true, ..Sample::default() };
        decrypt(&mut data, &[sample], &p, &key);
        assert_eq!(data, hex("6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51"));
    }

    /// Clear stretches are left alone and the counter runs on across the encrypted ones.
    #[test]
    fn clear_stretches_are_skipped() {
        let key: [u8; 16] = hex("2b7e151628aed2a6abf7158809cf4f3c").try_into().unwrap();
        let cipher = hex("874d6191b620e3261bef6864990db6ce9806f66b7970fdff8617187bb9fffdff");
        // Four clear bytes, twenty encrypted, three clear, twelve encrypted.
        let mut data = [b"HEAD".as_slice(), &cipher[..20], b"MID".as_slice(), &cipher[20..]].concat();
        let p = Protection { scheme: *b"cenc", iv_size: 16, ..Protection::default() };
        let sample = Sample { at: 0, len: data.len(), iv: hex("f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff"), parts: vec![(4, 20), (3, 12)], locked: true, ..Sample::default() };
        decrypt(&mut data, &[sample], &p, &key);
        let plain = hex("6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51");
        assert_eq!(data, [b"HEAD".as_slice(), &plain[..20], b"MID".as_slice(), &plain[20..]].concat());
    }

    /// The chained-block example of the same paper (F.2.2), then a pattern that leaves every second block clear.
    #[test]
    fn chained_blocks_match_the_standards_example() {
        let key: [u8; 16] = hex("2b7e151628aed2a6abf7158809cf4f3c").try_into().unwrap();
        let iv = hex("000102030405060708090a0b0c0d0e0f");
        let mut data = hex("7649abac8119b246cee98e9b12e9197d5086cb9b507219ee95db113a917678b2");
        data.extend_from_slice(b"tail");
        let p = Protection { scheme: *b"cbcs", constant_iv: iv.clone(), crypt: 0, skip: 0, ..Protection::default() };
        decrypt(&mut data, &[Sample { at: 0, len: 36, iv: Vec::new(), parts: Vec::new(), locked: true, ..Sample::default() }], &p, &key);
        assert_eq!(&data[..32], &hex("6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51")[..]);
        assert_eq!(&data[32..], b"tail");
        // One block encrypted, one clear: the clear block passes untouched and the chain carries on from the last encrypted one.
        let first = hex("7649abac8119b246cee98e9b12e9197d");
        let mut data = [first.as_slice(), b"0123456789abcdef".as_slice()].concat();
        let p = Protection { scheme: *b"cbcs", constant_iv: iv, crypt: 1, skip: 1, ..Protection::default() };
        decrypt(&mut data, &[Sample { at: 0, len: 32, iv: Vec::new(), parts: Vec::new(), locked: true, ..Sample::default() }], &p, &key);
        assert_eq!(&data[..16], &hex("6bc1bee22e409f96e93d7e117393172a")[..]);
        assert_eq!(&data[16..], b"0123456789abcdef");
    }
}
