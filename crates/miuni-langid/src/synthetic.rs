//! Deterministic synthetic romanization data for training and evaluation.

use miuni_core::LanguageId;
use miuni_english::COMMON_WORDS;

/// The language pool used by the baseline experiments.
///
/// The pool is data, not code shape: the scorer bank looks languages up by id,
/// and an assembly selects any 1..=3 of them.
pub const POOL: &[LanguageId] = &[
    LanguageId::ZH,
    LanguageId::JA,
    LanguageId::EN,
    LanguageId("ko"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrainingSegment {
    pub text: String,
    pub language: LanguageId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrainingExample {
    pub segments: Vec<TrainingSegment>,
}

impl TrainingExample {
    pub fn buffer(&self) -> String {
        self.segments
            .iter()
            .map(|segment| segment.text.as_str())
            .collect()
    }

    pub fn labels(&self) -> Vec<LanguageId> {
        let mut labels = Vec::new();
        for segment in &self.segments {
            labels.extend(std::iter::repeat_n(segment.language, segment.text.len()));
        }
        labels
    }

    pub fn boundaries(&self) -> Vec<usize> {
        let mut boundaries = vec![0];
        let mut offset = 0;
        for segment in &self.segments {
            offset += segment.text.len();
            boundaries.push(offset);
        }
        boundaries
    }
}

const PINYIN: &[&str] = &[
    "a", "ai", "an", "ang", "ao", "ba", "bai", "ban", "bang", "bao", "bei", "ben", "beng", "bi",
    "bian", "biao", "bie", "bin", "bing", "bo", "bu", "ca", "cai", "can", "cang", "cao", "ce",
    "cen", "ceng", "cha", "chai", "chan", "chang", "chao", "che", "chen", "cheng", "chi", "chong",
    "chou", "chu", "chua", "chuai", "chuan", "chuang", "chui", "chun", "chuo", "ci", "cong", "cou",
    "cu", "cuan", "cui", "cun", "cuo", "da", "dai", "dan", "dang", "dao", "de", "dei", "den",
    "deng", "di", "dia", "dian", "diao", "die", "ding", "diu", "dong", "dou", "du", "duan", "dui",
    "dun", "duo", "e", "ei", "en", "eng", "er", "fa", "fan", "fang", "fei", "fen", "feng", "fo",
    "fou", "fu", "ga", "gai", "gan", "gang", "gao", "ge", "gei", "gen", "geng", "gong", "gou",
    "gu", "gua", "guai", "guan", "guang", "gui", "gun", "guo", "ha", "hai", "han", "hang", "hao",
    "he", "hei", "hen", "heng", "hong", "hou", "hu", "hua", "huai", "huan", "huang", "hui", "hun",
    "huo", "ji", "jia", "jian", "jiang", "jiao", "jie", "jin", "jing", "jiong", "jiu", "ju",
    "juan", "jue", "jun", "ka", "kai", "kan", "kang", "kao", "ke", "ken", "keng", "kong", "kou",
    "ku", "kua", "kuai", "kuan", "kuang", "kui", "kun", "kuo", "la", "lai", "lan", "lang", "lao",
    "le", "lei", "leng", "li", "lia", "lian", "liang", "liao", "lie", "lin", "ling", "liu", "long",
    "lou", "lu", "lv", "luan", "lve", "lun", "luo", "ma", "mai", "man", "mang", "mao", "me", "mei",
    "men", "meng", "mi", "mian", "miao", "mie", "min", "ming", "miu", "mo", "mou", "mu", "na",
    "nai", "nan", "nang", "nao", "ne", "nei", "nen", "neng", "ni", "nian", "niang", "niao", "nie",
    "nin", "ning", "niu", "nong", "nou", "nu", "nv", "nuan", "nve", "nuo", "o", "ou", "pa", "pai",
    "pan", "pang", "pao", "pei", "pen", "peng", "pi", "pian", "piao", "pie", "pin", "ping", "po",
    "pou", "pu", "qi", "qia", "qian", "qiang", "qiao", "qie", "qin", "qing", "qiong", "qiu", "qu",
    "quan", "que", "qun", "ran", "rang", "rao", "re", "ren", "reng", "ri", "rong", "rou", "ru",
    "rua", "ruan", "rui", "run", "ruo", "sa", "sai", "san", "sang", "sao", "se", "sen", "seng",
    "sha", "shai", "shan", "shang", "shao", "she", "shei", "shen", "sheng", "shi", "shou", "shu",
    "shua", "shuai", "shuan", "shuang", "shui", "shun", "shuo", "si", "song", "sou", "su", "suan",
    "sui", "sun", "suo", "ta", "tai", "tan", "tang", "tao", "te", "teng", "ti", "tian", "tiao",
    "tie", "ting", "tong", "tou", "tu", "tuan", "tui", "tun", "tuo", "wa", "wai", "wan", "wang",
    "wei", "wen", "weng", "wo", "wu", "xi", "xia", "xian", "xiang", "xiao", "xie", "xin", "xing",
    "xiong", "xiu", "xu", "xuan", "xue", "xun", "ya", "yan", "yang", "yao", "ye", "yi", "yin",
    "ying", "yo", "yong", "you", "yu", "yuan", "yue", "yun", "za", "zai", "zan", "zang", "zao",
    "ze", "zei", "zen", "zeng", "zha", "zhai", "zhan", "zhang", "zhao", "zhe", "zhen", "zheng",
    "zhi", "zhong", "zhou", "zhu", "zhua", "zhuai", "zhuan", "zhuang", "zhui", "zhun", "zhuo",
    "zi", "zong", "zou", "zu", "zuan", "zui", "zun", "zuo",
];

const ROMAJI: &[&str] = &[
    "a",
    "i",
    "u",
    "e",
    "o",
    "ka",
    "ki",
    "ku",
    "ke",
    "ko",
    "ga",
    "gi",
    "gu",
    "ge",
    "go",
    "sa",
    "shi",
    "su",
    "se",
    "so",
    "za",
    "ji",
    "zu",
    "ze",
    "zo",
    "ta",
    "chi",
    "tsu",
    "te",
    "to",
    "da",
    "de",
    "do",
    "na",
    "ni",
    "nu",
    "ne",
    "no",
    "ha",
    "hi",
    "fu",
    "he",
    "ho",
    "ba",
    "bi",
    "bu",
    "be",
    "bo",
    "pa",
    "pi",
    "pu",
    "pe",
    "po",
    "ma",
    "mi",
    "mu",
    "me",
    "mo",
    "ya",
    "yu",
    "yo",
    "ra",
    "ri",
    "ru",
    "re",
    "ro",
    "wa",
    "wo",
    "n",
    "kya",
    "kyu",
    "kyo",
    "gya",
    "gyu",
    "gyo",
    "sha",
    "shu",
    "sho",
    "ja",
    "ju",
    "jo",
    "cha",
    "chu",
    "cho",
    "nya",
    "nyu",
    "nyo",
    "hya",
    "hyu",
    "hyo",
    "mya",
    "myu",
    "myo",
    "rya",
    "ryu",
    "ryo",
    "fa",
    "fi",
    "fe",
    "fo",
    "va",
    "vi",
    "vu",
    "ve",
    "vo",
    "ti",
    "di",
    "tu",
    "du",
    "tsa",
    "tsi",
    "tse",
    "tso",
    "she",
    "je",
    "che",
    "watashi",
    "anata",
    "arigatou",
    "sayounara",
    "konnichiha",
    "ohayou",
    "konbanwa",
    "sayonara",
    "tokyo",
    "toukyou",
    "nihongo",
    "gakkou",
    "sensei",
    "kyoushi",
    "seito",
    "shinbun",
    "jisho",
    "namae",
    "denwa",
    "terebi",
    "rajio",
    "kuruma",
    "michi",
    "yama",
    "kawa",
    "umi",
    "sora",
    "hi",
    "yuki",
    "ame",
    "kaze",
    "hana",
    "ki",
    "mori",
    "oka",
    "chichi",
    "haha",
    "ani",
    "ane",
    "tomodachi",
    "kazoku",
    "ie",
    "uchi",
    "hon",
    "kami",
    "pen",
    "tsukue",
    "isu",
    "sakura",
    "kani",
    "sushi",
    "ramen",
    "pasokon",
    "intaanetto",
    "matcha",
    "gakusei",
    "ryokou",
    "shin",
    "kan",
    "tou",
    "kyou",
    "zen",
    "uni",
    "sakana",
    "tabemasu",
    "nomimasu",
    "ikimasu",
    "kimasu",
    "shimasu",
    "benkyou",
    "shigoto",
    "daigaku",
    "nihon",
    "nihonjin",
    "gaikokujin",
    "ryouri",
    "musume",
    "musuko",
    "oishii",
    "tanoshii",
    "utsukushii",
];

const KOREAN: &[&str] = &[
    "a",
    "i",
    "u",
    "e",
    "o",
    "ga",
    "gi",
    "gu",
    "ge",
    "go",
    "na",
    "ni",
    "nu",
    "ne",
    "no",
    "da",
    "di",
    "du",
    "de",
    "do",
    "ra",
    "ri",
    "ru",
    "re",
    "ro",
    "ma",
    "mi",
    "mu",
    "me",
    "mo",
    "ba",
    "bi",
    "bu",
    "be",
    "bo",
    "sa",
    "si",
    "su",
    "se",
    "so",
    "ja",
    "ji",
    "ju",
    "je",
    "jo",
    "ha",
    "hi",
    "hu",
    "he",
    "ho",
    "an",
    "eon",
    "eun",
    "eul",
    "ui",
    "wa",
    "wo",
    "hangul",
    "hanguk",
    "hangugeo",
    "saram",
    "annyeong",
    "annyeonghaseyo",
    "gamsahamnida",
    "seoul",
    "busan",
    "jeju",
    "kimchi",
    "bibimbap",
    "saranghae",
    "haksaeng",
    "seonsaengnim",
    "johayo",
    "bap",
    "mul",
    "chaek",
    "jip",
    "hakgyo",
    "sigan",
    "ireum",
    "naneun",
    "dangsin",
    "uri",
    "geu",
    "igeot",
    "jeo",
    "neo",
    "na",
    "yeongeo",
    "daehanminguk",
    "korea",
    "seongham",
    "chucheon",
    "myeong",
    "sijang",
    "gyeongbokgung",
    "taegeukgi",
    "ajumma",
    "ajeossi",
    "oppa",
    "eonni",
    "noona",
    "hyeong",
    "dongsaeng",
    "chingu",
    "gyosu",
    "uisa",
    "gongwon",
    "dosigwan",
    "jiyeok",
    "simin",
    "jeongbo",
    "gyeolhon",
    "sidae",
    "hwangyeong",
    "munhwa",
    "yeoksa",
    "gyeongje",
    "jeongchi",
    "sahoe",
    "gyoyuk",
    "gwahak",
    "gisul",
    "yesul",
    "eumak",
    "yeonghwa",
    "drama",
    "norae",
    "chum",
    "geurim",
];

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0
    }

    fn range(&mut self, len: usize) -> usize {
        ((self.next() >> 32) as usize) % len
    }
}

fn pool(language: LanguageId) -> &'static [&'static str] {
    match language.as_str() {
        "zh" => PINYIN,
        "ja" => ROMAJI,
        "ko" => KOREAN,
        "en" => COMMON_WORDS,
        _ => COMMON_WORDS,
    }
}

pub fn is_supported(language: LanguageId) -> bool {
    POOL.contains(&language)
}

/// Legal syllable inventory for a romanized language, if it has one.
pub fn syllable_inventory(language: LanguageId) -> Option<&'static [&'static str]> {
    match language.as_str() {
        "zh" => Some(PINYIN),
        "ja" => Some(ROMAJI),
        "ko" => Some(KOREAN),
        _ => None,
    }
}

/// Word inventory for dictionary evidence. Romanized CJK pools contain words
/// alongside syllables, so they double as a coarse word list for now.
pub fn word_inventory(language: LanguageId) -> Option<&'static [&'static str]> {
    match language.as_str() {
        "en" => Some(COMMON_WORDS),
        "ja" => Some(ROMAJI),
        "ko" => Some(KOREAN),
        _ => None,
    }
}

/// Single-language training segments. Adding a language to the pool means
/// adding a call like this one, not changing any model code.
pub fn segments(language: LanguageId, count: usize, seed: u64) -> Vec<String> {
    let mut rng = Lcg(seed);
    let atoms = pool(language);
    (0..count)
        .map(|_| {
            let atom_count = if language == LanguageId::EN {
                1
            } else {
                1 + rng.range(3)
            };
            let mut text = String::new();
            for _ in 0..atom_count {
                text.push_str(atoms[rng.range(atoms.len())]);
            }
            text
        })
        .collect()
}

/// Mixed-language examples over the given selection.
///
/// Every example contains every selected language at least once, so a triple
/// exercises all three boundaries. The selection is a parameter: the same
/// generator serves `1`, `1+1`, `2+1` and `1+1+1`.
pub fn mixed_examples(languages: &[LanguageId], count: usize, seed: u64) -> Vec<TrainingExample> {
    let mut rng = Lcg(seed);
    let mut examples = Vec::with_capacity(count);

    for _ in 0..count {
        let segment_count = languages.len() + rng.range(2);
        let rotation = rng.range(languages.len());
        let mut segments = Vec::with_capacity(segment_count);

        for index in 0..segment_count {
            let language = languages[(rotation + index) % languages.len()];
            let atoms = pool(language);
            let atom_count = if language == LanguageId::EN {
                1
            } else {
                1 + rng.range(4)
            };
            let mut text = String::new();
            for _ in 0..atom_count {
                text.push_str(atoms[rng.range(atoms.len())]);
            }
            segments.push(TrainingSegment { text, language });
        }

        examples.push(TrainingExample { segments });
    }

    examples
}

/// Hand-written ambiguous cases kept out of the random training set.
pub fn ambiguous_examples() -> Vec<TrainingExample> {
    let cases = [
        ("woyong", "rust", LanguageId::ZH, LanguageId::EN),
        ("watashi", "nihongo", LanguageId::JA, LanguageId::JA),
        ("konnichiha", "rust", LanguageId::JA, LanguageId::EN),
        ("toukyou", "linux", LanguageId::JA, LanguageId::EN),
        ("shinbun", "wo", LanguageId::JA, LanguageId::ZH),
        ("kani", "sushi", LanguageId::JA, LanguageId::JA),
        ("wo", "rust", LanguageId::ZH, LanguageId::EN),
        ("ni", "hao", LanguageId::ZH, LanguageId::ZH),
        ("rust", "linux", LanguageId::EN, LanguageId::EN),
        ("gakkou", "niri", LanguageId::JA, LanguageId::EN),
        ("annyeong", "rust", LanguageId("ko"), LanguageId::EN),
        ("hanguk", "saram", LanguageId("ko"), LanguageId("ko")),
        ("seoul", "linux", LanguageId("ko"), LanguageId::EN),
    ];

    cases
        .into_iter()
        .map(|(left, right, left_lang, right_lang)| TrainingExample {
            segments: vec![
                TrainingSegment {
                    text: left.to_owned(),
                    language: left_lang,
                },
                TrainingSegment {
                    text: right.to_owned(),
                    language: right_lang,
                },
            ],
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dataset_is_deterministic_and_labeled() {
        let selection = [LanguageId::ZH, LanguageId::JA, LanguageId::EN];
        let first = mixed_examples(&selection, 32, 7);
        let second = mixed_examples(&selection, 32, 7);
        assert_eq!(first, second);

        for example in first {
            let buffer = example.buffer();
            let labels = example.labels();
            assert_eq!(buffer.len(), labels.len());
            assert_eq!(example.boundaries().len(), example.segments.len() + 1);
            assert_eq!(example.boundaries().last(), Some(&buffer.len()));
        }
    }

    #[test]
    fn generated_examples_contain_every_selected_language() {
        let selection = [LanguageId("ko"), LanguageId::ZH, LanguageId::EN];
        for example in mixed_examples(&selection, 64, 11) {
            let languages: std::collections::HashSet<_> = example
                .segments
                .iter()
                .map(|segment| segment.language)
                .collect();
            assert_eq!(languages.len(), selection.len());
        }
    }

    #[test]
    fn works_for_a_pair_and_a_single() {
        let pair = mixed_examples(&[LanguageId::JA, LanguageId::EN], 8, 3);
        assert_eq!(pair.len(), 8);

        let single = mixed_examples(&[LanguageId::ZH], 8, 3);
        assert!(single.iter().all(|example| {
            example
                .segments
                .iter()
                .all(|s| s.language == LanguageId::ZH)
        }));
    }
}
