import Foundation

public struct CalendarEvent: Equatable {
    public let id: String
    public let title: String
    public let start: Date
    public let end: Date
    public let allDay: Bool
    public let calendar: String
    public let attendees: [String]

    public init(id: String, title: String, start: Date, end: Date, allDay: Bool, calendar: String, attendees: [String]) {
        (self.id, self.title, self.start, self.end, self.allDay, self.calendar, self.attendees) = (id, title, start, end, allDay, calendar, attendees)
    }
}

public func upcoming(_ events: [CalendarEvent], now: Date, ahead: TimeInterval) -> [CalendarEvent] {
    events.filter { !$0.allDay && $0.end > now && $0.start <= now.addingTimeInterval(ahead) }
        .sorted { ($0.start, $0.title) < ($1.start, $1.title) }
}

// Quirk: 이름이 없는 초대 대상은 EventKit이 이메일을 name에 넣는다.
public func attendeeNames(_ raw: [String?]) -> [String] {
    var seen = Set<String>()
    return raw.compactMap { $0?.split(whereSeparator: \.isWhitespace).joined(separator: " ") }
        .filter { !$0.isEmpty && !$0.contains("@") && seen.insert($0).inserted }
}

public func eventTitle(_ raw: String?) -> String? {
    let t = (raw ?? "").split(whereSeparator: \.isWhitespace).joined(separator: " ")
    return t.isEmpty ? nil : String(t.prefix(200))
}

public struct NextOptions: Equatable {
    public var ahead: Int = 15
    public var exclude: [String] = []

    public static func parse(_ args: [String]) throws -> NextOptions {
        var o = NextOptions()
        var it = args.makeIterator()
        while let a = it.next() {
            switch a {
            case "--ahead":
                guard let v = it.next(), let n = Int(v), (1...1440).contains(n) else { throw UsageError(description: "--ahead는 1~1440분입니다") }
                o.ahead = n
            case "--exclude":
                guard let v = it.next(), !v.isEmpty else { throw UsageError(description: "--exclude에 캘린더 ID가 필요합니다") }
                o.exclude.append(v)
            default: throw UsageError(description: "알 수 없는 옵션: \(a)")
            }
        }
        return o
    }
}

public func overlapping(_ events: [CalendarEvent], from: Date, to: Date) -> [CalendarEvent] {
    events.filter { $0.end > from && $0.start < to }.sorted { ($0.start, $0.title) < ($1.start, $1.title) }
}

public struct RangeOptions: Equatable {
    public var from: Date
    public var days: Int = 7
    public var exclude: [String] = []

    public var to: Date { Calendar.current.date(byAdding: .day, value: days, to: from) ?? from }

    public static func parse(_ args: [String], calendar: Calendar = .current) throws -> RangeOptions {
        var from: Date?
        var days = 7
        var exclude: [String] = []
        var it = args.makeIterator()
        while let a = it.next() {
            switch a {
            case "--from":
                let parts = (it.next() ?? "").split(separator: "-").compactMap { Int($0) }
                guard parts.count == 3, let d = calendar.date(from: DateComponents(year: parts[0], month: parts[1], day: parts[2])),
                      calendar.component(.day, from: d) == parts[2] else { throw UsageError(description: "--from은 YYYY-MM-DD입니다") }
                from = d
            case "--days":
                guard let v = it.next(), let n = Int(v), (1...31).contains(n) else { throw UsageError(description: "--days는 1~31일입니다") }
                days = n
            case "--exclude":
                guard let v = it.next(), !v.isEmpty else { throw UsageError(description: "--exclude에 캘린더 ID가 필요합니다") }
                exclude.append(v)
            default: throw UsageError(description: "알 수 없는 옵션: \(a)")
            }
        }
        guard let from else { throw UsageError(description: "--from이 필요합니다") }
        return RangeOptions(from: from, days: days, exclude: exclude)
    }
}
