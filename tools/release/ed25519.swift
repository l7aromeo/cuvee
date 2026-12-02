// The Ed25519 keys that sign Cuvee's updates, as Sparkle stores them: the
// private key is the base64 of its 32-byte seed, the public key the base64 of
// its 32 bytes. CryptoKit does the work, so no key passes through the
// Keychain, where Sparkle's own generate_keys would keep it.
//
//   swift ed25519.swift generate <private-key-file>
//       Writes a new private key to the file, which must not exist, and
//       prints the public key.
//   swift ed25519.swift public < <private-key-file>
//       Prints the public key of the private key on standard input.
//   swift ed25519.swift verify <public-key> <file> <signature>
//       Exits 0 when the base64 signature is the key's signature of the file.

import CryptoKit
import Foundation

/// Exit status for wrong arguments, as sysexits.h names it.
let usageError: Int32 = 64
/// Exit status for a key or signature that cannot be read.
let dataError: Int32 = 65
/// Exit status for a signature that does not match.
let mismatch: Int32 = 1

func fail(_ message: String, _ status: Int32) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(status)
}

func privateKey(base64 text: String) -> Curve25519.Signing.PrivateKey {
    let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard let seed = Data(base64Encoded: trimmed),
        let key = try? Curve25519.Signing.PrivateKey(rawRepresentation: seed)
    else { fail("the private key is not the base64 of a 32-byte Ed25519 seed", dataError) }
    return key
}

let arguments = Array(CommandLine.arguments.dropFirst())
switch arguments.first {
case "generate" where arguments.count == 2:
    let path = arguments[1]
    let key = Curve25519.Signing.PrivateKey()
    let text = Data((key.rawRepresentation.base64EncodedString() + "\n").utf8)
    // Never over an existing key, and readable by its owner only from the
    // start.
    let descriptor = open(path, O_WRONLY | O_CREAT | O_EXCL, 0o600)
    if descriptor < 0 { fail("could not create \(path): \(String(cString: strerror(errno)))", dataError) }
    let handle = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
    do {
        try handle.write(contentsOf: text)
        try handle.close()
    } catch { fail("could not write \(path): \(error)", dataError) }
    print(key.publicKey.rawRepresentation.base64EncodedString())
case "public" where arguments.count == 1:
    let input = String(decoding: FileHandle.standardInput.readDataToEndOfFile(), as: UTF8.self)
    print(privateKey(base64: input).publicKey.rawRepresentation.base64EncodedString())
case "verify" where arguments.count == 4:
    guard let publicBytes = Data(base64Encoded: arguments[1]),
        let publicKey = try? Curve25519.Signing.PublicKey(rawRepresentation: publicBytes)
    else { fail("the public key is not the base64 of 32 bytes", dataError) }
    guard let file = FileManager.default.contents(atPath: arguments[2])
    else { fail("cannot read \(arguments[2])", dataError) }
    guard let signature = Data(base64Encoded: arguments[3])
    else { fail("the signature is not base64", dataError) }
    if !publicKey.isValidSignature(signature, for: file) {
        fail("the signature does not match \(arguments[2])", mismatch)
    }
default:
    fail(
        "usage: ed25519.swift generate <private-key-file> | public | verify <public-key> <file> <signature>", usageError
    )
}
