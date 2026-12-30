use super::{Measure, MeasureResolver, Source};

impl Measure {
    pub(super) fn inherit(&mut self, previous_measure: &mut Self, resolver: &MeasureResolver<'_>) {
        self.events.inherit(&previous_measure.events);
        self.average.inherit(&mut previous_measure.average);
        match (&mut self.source, &mut previous_measure.source) {
            (Source::Input(next), Source::Input(previous))
            | (Source::Clipboard(next), Source::Clipboard(previous)) => {
                *next = std::mem::take(previous)
            }
            (Source::AdvancedCPU(next), Source::AdvancedCPU(previous)) => next.inherit(previous),
            (Source::Audio(next), Source::Audio(previous)) => next.inherit(previous),
            (Source::AudioLevel(next), Source::AudioLevel(previous)) => next.inherit(previous),
            (Source::Cpu(next), Source::Cpu(previous)) => next.inherit(previous),
            (Source::Calc(next), Source::Calc(previous)) => next.inherit(previous),
            (Source::Loop(next), Source::Loop(previous))
                if self.invert == previous_measure.invert =>
            {
                next.inherit(previous)
            }
            (Source::Script(next), Source::Script(previous)) => next.inherit(previous),
            (Source::Web(next), Source::Web(previous)) => next.inherit(previous),
            (Source::WebNowPlaying(next), Source::WebNowPlaying(previous)) => {
                next.inherit(previous)
            }
            (Source::Gpmdp(next), Source::Gpmdp(previous)) => next.inherit(previous),
            (Source::Ping(next), Source::Ping(previous)) => next.inherit(previous),
            (Source::PerfMon(next), Source::PerfMon(previous)) => next.inherit(previous),
            (Source::NowPlaying(next), Source::NowPlaying(previous)) => next.inherit(previous),
            (Source::Plugin(next), Source::Plugin(previous)) => {
                next.inherit(previous, resolver.ini, resolver.values, Some(resolver));
            }
            (Source::WifiStatus(next), Source::WifiStatus(previous)) => next.inherit(previous),
            (Source::UDisk(next), Source::UDisk(previous)) => next.inherit(previous),
            (Source::RunCommand(next), Source::RunCommand(previous)) => next.inherit(previous),
            (Source::Mouse(next), Source::Mouse(previous)) => next.inherit(previous),
            (Source::HotKey(next), Source::HotKey(previous)) => next.inherit(previous),
            (Source::CursorColor(next), Source::CursorColor(previous)) => next.inherit(previous),
            (Source::DragDrop(next), Source::DragDrop(previous)) => next.inherit(previous),
            _ => {}
        }
    }
}
