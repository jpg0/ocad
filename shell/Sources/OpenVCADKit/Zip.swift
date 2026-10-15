import Foundation

public struct ZipEntry {
    public let name: String
    public let data: Data

    public init(name: String, data: Data) {
        self.name = name
        self.data = data
    }
}

public enum ZipError: Error, CustomStringConvertible {
    case entryTooLarge(String)
    case archiveTooLarge

    public var description: String {
        switch self {
        case .entryTooLarge(let name):
            return "\(name) is larger than 4 GiB, which a ZIP without ZIP64 cannot store"
        case .archiveTooLarge:
            return "the archive is larger than 4 GiB, which a ZIP without ZIP64 cannot store"
        }
    }
}

public enum Zip {
    private static let localHeaderSignature: UInt32 = 0x04034b50
    private static let directoryHeaderSignature: UInt32 = 0x02014b50
    private static let endOfDirectorySignature: UInt32 = 0x06054b50
    private static let version: UInt16 = 20
    private static let storedMethod: UInt16 = 0
    private static let fixedTime: UInt16 = 0
    private static let fixedDate: UInt16 = 0x0021

    public static func stored(_ entries: [ZipEntry]) throws -> Data {
        var archive = Data()
        var directory = Data()
        var written: [(name: [UInt8], offset: UInt32, crc: UInt32, size: UInt32)] = []

        for entry in entries {
            let name = Array(entry.name.utf8)
            guard let nameLength = UInt16(exactly: name.count),
                let size = UInt32(exactly: entry.data.count),
                let offset = UInt32(exactly: archive.count)
            else { throw ZipError.entryTooLarge(entry.name) }
            let crc = crc32(entry.data)

            archive.append32(localHeaderSignature)
            archive.append16(version)
            archive.append16(0)
            archive.append16(storedMethod)
            archive.append16(fixedTime)
            archive.append16(fixedDate)
            archive.append32(crc)
            archive.append32(size)
            archive.append32(size)
            archive.append16(nameLength)
            archive.append16(0)
            archive.append(contentsOf: name)
            archive.append(entry.data)

            written.append((name, offset, crc, size))
        }

        guard let directoryOffset = UInt32(exactly: archive.count),
            let entryCount = UInt16(exactly: written.count)
        else { throw ZipError.archiveTooLarge }

        for item in written {
            directory.append32(directoryHeaderSignature)
            directory.append16(version)
            directory.append16(version)
            directory.append16(0)
            directory.append16(storedMethod)
            directory.append16(fixedTime)
            directory.append16(fixedDate)
            directory.append32(item.crc)
            directory.append32(item.size)
            directory.append32(item.size)
            directory.append16(UInt16(item.name.count))
            directory.append16(0)
            directory.append16(0)
            directory.append16(0)
            directory.append16(0)
            directory.append32(0)
            directory.append32(item.offset)
            directory.append(contentsOf: item.name)
        }

        guard let directorySize = UInt32(exactly: directory.count) else {
            throw ZipError.archiveTooLarge
        }

        archive.append(directory)
        archive.append32(endOfDirectorySignature)
        archive.append16(0)
        archive.append16(0)
        archive.append16(entryCount)
        archive.append16(entryCount)
        archive.append32(directorySize)
        archive.append32(directoryOffset)
        archive.append16(0)
        return archive
    }
}

private let crcTable: [UInt32] = (0..<256).map { value -> UInt32 in
    var remainder = UInt32(value)
    for _ in 0..<8 {
        remainder = (remainder & 1) != 0 ? 0xEDB88320 ^ (remainder >> 1) : remainder >> 1
    }
    return remainder
}

private func crc32(_ data: Data) -> UInt32 {
    var remainder: UInt32 = 0xFFFFFFFF
    for byte in data {
        remainder = crcTable[Int((remainder ^ UInt32(byte)) & 0xFF)] ^ (remainder >> 8)
    }
    return remainder ^ 0xFFFFFFFF
}

private extension Data {
    mutating func append16(_ value: UInt16) {
        var littleEndian = value.littleEndian
        Swift.withUnsafeBytes(of: &littleEndian) { append(contentsOf: $0) }
    }

    mutating func append32(_ value: UInt32) {
        var littleEndian = value.littleEndian
        Swift.withUnsafeBytes(of: &littleEndian) { append(contentsOf: $0) }
    }
}
