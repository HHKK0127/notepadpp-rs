//! Spell checking (Notepad++ Spell Checker / Hunspell dictionary stand-in).
//!
//! A lightweight dictionary backed by a built-in list of common English words
//! plus optional external word lists. External dictionaries are loaded from:
//!
//! - `<config>/spell/*.dic` / `*.txt` (+ matching `*.aff`)
//! - `<config>/spell.txt`
//! - `/usr/share/dict/words`, `/usr/share/dict/american-english`
//! - `/usr/share/hunspell/en_US.dic`, `/usr/share/myspell/dicts/en_US.dic`
//!
//! Hunspell `.dic` files are read as one word per line; a leading count line
//! is ignored. When a matching `.aff` file is found, its `SFX`/`PFX` rules are
//! applied to expand inflected forms (a practical subset of the Hunspell
//! affix syntax: literal, `.`, `[...]` and `[^...]` conditions).

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use crate::config::Config;

/// Words always considered correct. Kept deliberately broad so enabling the
/// checker on source code produces few false positives.
const BUILTIN_WORDS: &str = "\
a able about above accept access according account across act action active activity actual add address \
admin after again against age agent ago agree air all allow almost alone along already also although always \
among amount analysis and animal another answer any anyone anything appear apply approach area argue arm around \
arrive art article as ask asset assume at attack attempt attention author auto available avoid away back bad \
bar base basic be beautiful because become bed before begin behavior behind being believe below benefit best \
better between beyond big bill bit black block blue board body book both bottom box boy break bring broad \
brother budget build building business but buy by call camera campaign can cancer candidate capital car card \
care career carry case catch cause cell center central century certain certainly chair challenge chance change \
character charge check child choice choose church citizen city civil claim class clear close coach cold collection \
college color come commercial common community company compare computer concern condition conference congress \
consider consumer contain continue control cost could country couple course court cover create crime cultural cup \
current customer cut dark data daughter day dead deal death debate decade decide decision deep defense degree \
democratic describe design despite detail determine develop development die difference different difficult dinner \
direction director discover discuss disease do doctor dog door down draw dream drive drop drug during each early \
east easy eat economic economy edge education effect effort eight either election else employee end energy enjoy \
enough enter entire environment environmental especially establish even evening event ever every everybody everyone \
everything evidence exactly example executive exist expect experience expert explain eye face fact factor fail fall \
family far fast father fear federal feel feeling few field fight figure fill film final finally financial find fine \
finger finish fire firm first fish five floor fly focus follow food foot for force foreign forget form former \
forward four free friend from front full fund future game garden gas general generation get girl give glass go \
goal good government great green ground group grow growth guess gun guy hair half hand hang happen happy hard \
have has he head health hear heart heat heavy help her here herself high him himself his history hit hold home hope \
hospital hot hotel hour house how however huge human hundred husband i idea identify if image imagine impact \
important improve in include including increase indeed indicate individual industry information inside instead \
institution interest interesting international interview into investment involve issue it item its itself job join \
just keep key kid kill kind kitchen know knowledge land language large last late later laugh law lawyer lay lead \
leader learn least leave left leg legal less let letter level lie life light like likely line list listen little \
live local long look lose loss lot love low machine magazine main maintain major make man manage management \
manager many market marriage material matter may maybe me mean measure media medical meet meeting member memory \
mention message method middle might military million mind minute miss mission model modern moment money month more \
morning most mother mouth move movement movie much music must my myself name nation national natural nature near \
nearly necessary need network never new news newspaper next nice night no none nor north not note nothing notice \
now number occur of off offer office officer official often oh oil ok old on once one only onto open operation \
opportunity option or order organization other others our out outside over own owner page pain painting paper \
parent part participant particular particularly partner party pass past patient pattern pay peace people per \
perform performance perhaps period person personal phone physical pick picture piece place plan plant play player \
point police policy political politics poor popular population position positive possible power practice prepare \
present president pressure pretty prevent price private probably problem process produce product production \
professional professor program project property protect prove provide public pull purpose push put quality question \
quickly quite race radio raise range rate rather reach read ready real reality realize really reason receive recent \
recently recognize record red reduce reflect region relate relationship religious remain remember remove report \
represent republican require research resource respond response responsibility rest result return reveal rich right \
rise risk road rock role room rule run safe same save say scene school science scientist score sea season seat \
second section security see seek seem sell send senior sense series serious serve service set seven several sex \
sexual shake share she shoot short shot should shoulder show side sign significant similar simple simply since \
sing single sister sit site situation six size skill skin small smile so social society soldier some somebody \
someone something sometimes son song soon sort sound source south southern space speak special specific speech \
spend sport spring staff stage stand standard star start state statement station stay step still stock stop store \
story strategy street strong structure student study stuff style subject success successful such suddenly suffer \
suggest summer support sure surface system table take talk task tax teach teacher team technology television tell \
ten tend term test text than thank that the their them themselves then theory there these they thing think third \
this those though thought thousand threat three through throughout throw thus time to today together tonight too \
top total tough toward town trade traditional training travel treat treatment tree trial trip trouble true truth \
try turn tv two type under understand unit until up upon us use usually value various very victim view violence \
visit voice vote wait walk wall want war watch water way we weapon wear week weight well west western what whatever \
when where whether which while white who whole whom whose why wide wife will win wind window wish with within \
without woman wonder word work worker world worry would write writer wrong yard yeah year yes yet you young your \
yourself ability absence absolute absorb abstract abuse academic accident accompany accomplish accurate accuse \
achieve acknowledge acquire adapt adequate adjust admire admit adopt advance advantage adventure advertise advice \
affair affect afford afraid afternoon agency agenda aggressive aircraft airport alcohol alive alliance allocate \
alter alternative amazing ambition analyze ancient anger angle angry announce annual anxiety anxious apart apparent \
appeal apple appoint appreciate appropriate approve approximate arbitrary architect archive argue arise arrange \
arrest arrow ash aside aspect assembly assess assign assist associate association atmosphere attach attract \
attribute audience audio audit author authority autumn availability average award aware awareness awful background \
balance ban band bank bare barrier basis battle bear beat beauty bedroom beer beginning behalf belief bell belong \
belt bench bend beneath berry beside bet bind birth bishop bite bitter blade blame blank blanket blind blow boat \
bond bone border bore borrow boss bottle boundary bow bowl brain branch brand brave bread breakfast breast breath \
breathe brick bridge brief bright brilliant broad broken brother brown brush bubble bucket burst bury bus bush \
button cabin cable cake calculate calendar calm campaign canal cancel candidate candle capable capacity capture \
carbon careful carefully carrier cast castle casual category cattle ceiling celebrate ceremony chain chamber \
channel chapter charge charity charm chart chase cheap cheat check cheek cheer cheese chest chicken chief chip \
chocolate choice church circle circuit circumstance cite citizen city claim classic classroom clean clerk clever \
click client cliff climate climb clinic clock cloth clothes cloud club clue coach coal coast coat code coffee \
coin cold collapse colleague collect college colony column combine comfort command comment commit committee \
commodity complex component compose compound comprehensive compromise compute concentrate concept concern concert \
conclude concrete condition conduct confirm conflict confuse connect conscious consequence conservative consider \
consistent constant constitute construct consult consume contact contain contemporary content contest context \
contract contrast contribute convention conversation convert convince cook cookie cool cope copy core corner \
corporate correct correspond cost cottage cotton couch council count counter county couple courage course court \
cousin cover cow crack craft crash crazy cream create creature credit crew crime crisis criteria critic critical \
crop cross crowd crucial cruel crush cry crystal culture cure curious currency current curriculum curve custom \
cycle daily damage dance danger dare dark dash database date daughter dawn deal debate debt decade December \
decent decide declare decline decorate decrease dedicate deed deep deer defeat defend define definite degree \
delay deliberate delicate deliver demand democracy demonstrate deny depart depend deposit depression depth \
derive describe desert deserve design desire desk desperate despite destroy detail detect determine develop \
device devote dialogue diamond diary dictionary diet differ difficulty dig digital dimension dinner direct \
dirty disability disagree disappear disappoint disaster discipline discount discover discuss disease dismiss \
display distance distinct distinguish distribute district disturb divide divorce document dollar domestic \
dominate donate double doubt download downtown dozen draft drag drama dramatic draw drawer dream dress drift \
drill drink drive driver drop dry duck due dull dust duty eager ear earn earth ease eastern easy echo economy \
edge edit educate effective efficient egg eight either elderly elect electric electricity electronic element \
elementary eliminate elsewhere email embrace emerge emergency emotion emotional emphasis emphasize empire employ \
empty enable encounter encourage enemy energy enforce engage engine engineer enhance enjoy enormous enough \
ensure enterprise entertain entire entrance entry envelope equal equipment equivalent error escape especially \
essay essential establish estate estimate ethnic evaluate even event eventually ever evidence evil evolution \
evolve exact examine exceed excellent except exchange excite exclude excuse execute exercise exhaust exhibit \
exist exit expand expansion expect expense expensive experiment expert explain explode explore explosion export \
expose express extend extension extensive extent external extra extraordinary extreme eye fabric facilitate \
factor factory faculty fade fail failure fair fairly faith fall false familiar famous fan fancy fantasy farm \
fashion fast fat fatal fate father fault favor favorite fear feature federal fee feed feel fellow female fence \
festival fetch fever few fiber fiction field fifteen fifth fifty fight figure file fill filter final finance \
financial find finding fine finger finish fire firm first fiscal fish fist fit fitness five fix flag flame flash \
flat flavor flee flesh flight float flood floor flow flower fluid fly focus fold folk follow fond food fool \
foot football force forecast foreign forest forever forge forget forgive fork formal format former formula \
fortune forward found foundation founder fountain four fraction frame framework free freedom freeze frequency \
frequent fresh friendly friendship front fruit frustrate fuel full fully fun function fund fundamental funny \
furniture further future gain gallery game gang gap garage garbage garden garlic gas gate gather gear gender \
gene general generate generous genetic gentle gentleman genuine geography gesture ghost giant gift girl give \
glad glance glass global glove glow glue goal gold golden golf good goods govern government grab grace grade \
gradually graduate grain grand grandfather grandmother grant grape grass grateful grave gray great greatest \
green greet grey grief grin grind grip grocery ground group grow growth guarantee guard guess guest guide guilt \
guilty guitar gun habit hair half hall halt hand handful handle hang happen happy harbor hard hardly harm harsh \
harvest hat hate haul have hazard head headache headline headquarters health healthy hear hearing heart heat \
heaven heavy heel height hell hello helmet help helpful hence herb here heritage hero herself hesitate hidden \
hide high highlight highly highway hill him himself hint hip hire historian historic history hit hold hole \
holiday hollow holy home honest honey honor hook hope horizon horn horror horse hospital host hot hotel hour \
house household housing how however hug huge human humor hundred hunger hungry hunt hunter hurry hurt husband \
ice icon idea ideal identical identify identity ignore ill illegal illness illustrate image imagination imagine \
immediate immediately immense immigrant impact implement imply import importance important impose impossible \
impress impression impressive improve improvement impulse inch incident include income increase incredible \
indeed independence independent index indicate individual industrial industry inevitable infant infection \
inflation influence inform information ingredient initial initiative injury inner innocent inquiry insect insert \
inside insight insist inspire install instance instead institute instruction instrument insurance intellectual \
intelligence intend intense intensity intention interaction interest interested interesting internal internet \
interpret interrupt interval intervention interview intimate introduce introduction invade invest investigate \
investment invite involve iron island isolate issue item its itself jacket jail January jar jaw jazz jeans \
jewel job join joint joke journal journalist journey joy judge judgment juice jump June junior jury just \
justice justify keen keep key keyboard kick kid kill killer kilometer kind king kiss kit kitchen knee knife \
knock know knowledge lab label labor lack ladder lady lake lamp land landscape lane language lap large largely \
laser last late lately later latter laugh launch laundry law lawn lawsuit lawyer lay layer lazy lead leader \
leadership leaf league lean learn learning least leather leave lecture left leg legacy legal legend legislation \
legitimate lemon lend length lens less lesson letter level liberal liberty library license lie life lifestyle \
lift light like likely limb limit limited line link lip liquid list listen literally literary literature little \
live lively living load loan lobby local locate location lock log logic lonely long look loose lord lose loss \
lost lot loud love lovely lover low lower luck lucky lunch lung machine mad magazine magic mail main mainly \
maintain maintenance major majority make maker makeup male mall man manage management manager mandate manner \
manufacturer many map margin mark market marketing marriage married marry mask mass massive master match \
material math matter maximum may maybe mayor meal mean meaning meanwhile measure meat mechanism media medical \
medicine medium meet meeting melt member membership memory mental mention menu merchant mere merely mess message \
metal meter method middle midnight might mild mile military milk million mind mine mineral minimal minimum \
minister minor minority minute miracle mirror miss missile mission mistake mix mixture mobile mode model moderate \
modern modest modify mom moment money monitor month mood moon moral more moreover morning mortgage most mostly \
mother motion motivation motor mount mountain mouse mouth move movement movie much multiple murder muscle museum \
music musical musician must mutual myself mystery naked name narrative narrow nation national native natural \
naturally nature navy near nearby nearly neat necessarily necessary neck need negative negotiate neighbor \
neighborhood neither nerve nervous net network neutral never nevertheless new newly news newspaper next nice \
night nightmare nine no nobody node noise none nonetheless nor normal normally north northern nose not note \
nothing notice notion novel November now nowhere nuclear number numerous nurse nut object objective obligation \
observation observe obtain obvious obviously occasion occasional occupy occur ocean October odd odds of off \
offense offensive offer office officer official often oil okay old Olympic on once one ongoing onion online only \
onto open opening operate operation operator opinion opponent opportunity oppose opposite opposition option or \
orange order ordinary organic organization organize origin original other otherwise ought our ourselves out \
outcome outdoor outer outline output outside oven over overall overcome overlook owe own owner ownership pace \
pack package page pain painful paint painter painting pair pale palm panel panic paper parent park parking part \
participant participate particular particularly partly partner partnership party pass passage passenger passion \
past patch path patient pattern pause pay payment peace peak peer penalty people pepper per perceive percentage \
perception perfect perfectly perform performance perhaps period permanent permission permit person personal \
personality personally personnel perspective persuade pet phase phenomenon philosophy phone photo photograph \
photographer phrase physical physically physician piano pick picture pie piece pile pilot pine pink pipe pitch \
place plain plan plane planet planning plant plastic plate platform play player please pleasure plenty plot plus \
pocket poem poet poetry point pole police policy political politically politician politics poll pollution pool \
poor pop popular population porch port portion portrait portray pose position positive possess possession \
possibility possible possibly post pot potato potential potentially pound pour poverty powder power powerful \
practical practice pray prayer precisely predict prefer preference pregnancy pregnant preparation prepare \
presence present presentation preserve president press pressure pretend pretty prevent previous previously price \
pride priest primarily primary prime principal principle print prior priority prison prisoner privacy private \
probably problem procedure proceed process produce producer product production profession professional professor \
profile profit program progress project prominent promise promote prompt proof proper properly property proportion \
proposal propose proposed prosecutor prospect protect protection protein protest proud prove provide provider \
province provision psychological psychologist psychology public publication publicly publish publisher pull \
punishment purchase pure purpose pursue push put qualify quality quarter quarterback question quick quickly quiet \
quietly quit quite quote race racial radical radio rail rain raise range rank rapid rapidly rare rarely rate \
rather rating ratio raw reach react reaction read reader reading ready real reality realize really reason \
reasonable recall receive recent recently recipe recognition recognize recommend recommendation record recording \
recover recovery red reduce reduction refer reference reflect reform refugee refuse regard regarding regardless \
regime region regional register regular regularly regulate regulation reinforce reject relate relation relationship \
relative relatively relax release relevant relief religion religious rely remain remaining remarkable remember \
remind remote remove repeat replace reply report reporter represent representation representative republican \
reputation request require requirement research researcher resemble reservation resident resist resistance \
resolution resolve resort resource respect respond respondent response responsibility responsible rest restaurant \
restore restriction result retain retire retirement return reveal revenue review revolution rhythm rice rich rid \
ride rifle right ring rise risk river road rock role roll romantic roof room root rope rose rough roughly round \
route routine row rub rule run running rural rush sacred sad safe safety sake salad salary sale sales salt same \
sample sanction sand satellite satisfaction satisfy sauce save saving say scale scandal scared scenario scene \
schedule scheme scholar scholarship school science scientific scientist scope score scream screen script sea \
search season seat second secret secretary section sector secure security see seed seek seem segment select \
selection self sell senate senator send senior sense sensitive sentence separate sequence series serious \
seriously serve service session set setting settle settlement seven several severe sex sexual shade shadow shake \
shall shallow shape share sharp she sheet shelf shell shelter shift shine ship shirt shock shoe shoot shooting \
shop shopping shore short shortly shot should shoulder shout show shower shrug shut shy sick side sigh sight \
sign signal signature significance significant significantly silence silent silver similar similarly simple \
simply sin since sing singer single sink sir sister sit site situation six size ski skill skin skirt sky slave \
sleep slice slide slight slightly slip slow slowly small smart smell smile smoke smooth snap snow so social \
society soft software soil solar soldier sole solid solution solve some somebody somehow someone something \
sometimes somewhat somewhere son song soon sophisticated sorry sort soul sound soup source south southern \
space spare speak speaker special specialist species specific specifically speech speed spend spending spin \
spirit spiritual split spokesman sponsor sport spot spread spring square squeeze stability stable staff stage \
stake stand standard standing star stare start state statement station statistics status stay steady steal steel \
step stick still stir stock stomach stone stop storage store storm story straight strange stranger strategic \
strategy stream street strength strengthen stress stretch strict strike string strip stroke strong strongly \
structure struggle student studio study stuff stupid style subject submit subsequent substance substantial \
succeed success successful successfully such sudden suddenly sue suffer sufficient sugar suggest suggestion suit \
summer summit sun super supply support supporter suppose supposed supreme sure surely surface surgery surprise \
surprised surprising surround survey survival survive survivor suspect sustain swear sweep sweet swim swing \
switch symbol symptom system table tablespoon tactic tail take tale talent talk tall tank tape target task taste \
tax taxpayer tea teach teacher teaching team tear teaspoon technical technique technology teen teenager \
telephone telescope television tell temperature temporary tend tendency tension tent term terms terrible territory \
terror terrorism terrorist test testify testimony testing text than thank thanks that the theater their them \
theme themselves then theory therapy there therefore these they thick thin thing think thinking third thirty \
this those though thought thousand threat threaten three throat through throughout throw thus ticket tie tight \
time tiny tip tire tired tissue title to tobacco today toe together tomato tomorrow tone tongue tonight too tool \
tooth top topic toss total totally touch tough tour tourist tournament toward towards tower town toy trace track \
trade tradition traditional traffic tragedy trail train training transfer transform transformation transition \
translate transportation travel treat treatment treaty tree trend trial tribe trick trip troop trouble truck true \
truly trust truth try tube tunnel turn tv twelve twenty twice twin two type typical typically ugly ultimate \
ultimately unable uncle under undergo understand understanding unfortunately uniform union unique unit united \
universal universe university unknown unless unlike unlikely until unusual up upon upper urban urge us use used \
useful user usual usually utility vacation valley valuable value variable variation variety various vary vast \
vegetable vehicle venture version versus very vessel veteran via victim victory video view viewer village violate \
violence violent virtually virtue virus visible vision visit visitor visual vital voice volume volunteer vote \
voter vs vulnerable wage wait wake walk wall wander want war warm warn warning wash waste watch water wave way \
we weak weakness wealth wealthy weapon wear weather wedding week weekend weekly weigh weight welcome welfare well \
west western wet what whatever wheel when whenever where whereas whether which while whisper white who whole \
whom whose why wide widely widespread wife wild will willing win wind window wine wing winner winter wipe wire \
wisdom wise wish with withdraw within without witness woman wonder wonderful wood wooden word work worker \
working works workshop world worried worry worth would wound wrap write writer writing wrong yard yeah year \
yellow yes yesterday yet yield you young your yourself youth zone
";

/// Common source-code keywords and identifiers so enabling the checker on code
/// does not underline basic syntax.
const CODE_WORDS: &str = "\
fn let mut impl struct enum trait pub use mod crate self super async await const static match ref dyn where \
unsafe extern type var def class return import from function null undefined true false none nil print input \
string int bool float char vec usize isize i32 i64 u32 u64 f32 f64 str option result some ok err vec \
if else for while loop break continue in as is not and or try catch throw new this void public private \
protected final abstract interface extends implements package namespace using template typename sizeof \
typedef virtual override operator friend inline explicit constexpr noexcept decltype nullptr std cout cin \
endl printf scanf malloc free include define endif ifdef ifndef pragma return yield lambda func go defer \
chan select range map slice make append len cap copy delete close panic recover interface package \
fn main foo bar baz hello world config color theme file edit view help window dialog button panel \
error warning info debug trace log test tests assert expect mock render update draw paint layout \
";

/// A loaded dictionary of lowercase words.
#[derive(Debug, Clone, Default)]
pub struct Dictionary {
    words: HashSet<String>,
}

/// One Hunspell affix rule (`SFX`/`PFX` line).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AffixRule {
    /// Flag character(s) that trigger this rule (usually one char).
    pub flag: String,
    /// `true` for `PFX`, `false` for `SFX`.
    pub is_prefix: bool,
    /// Suffix/prefix to remove before appending (`""` for `0`).
    pub strip: String,
    /// Suffix/prefix to append (`""` for `0`).
    pub add: String,
    /// Condition matched against the stem (`.` = any).
    pub condition: String,
}

/// The affix rules parsed from a Hunspell `.aff` file.
#[derive(Debug, Clone, Default)]
pub struct AffixRules {
    rules: Vec<AffixRule>,
}

impl AffixRules {
    /// Parse `SFX`/`PFX` rules from a Hunspell `.aff` document.
    pub fn parse(text: &str) -> Self {
        let mut rules = Vec::new();
        for line in text.lines() {
            let line = line.trim();
            let mut parts = line.split_whitespace();
            let kind = match parts.next() {
                Some("SFX") => false,
                Some("PFX") => true,
                _ => continue,
            };
            let flag = match parts.next() {
                Some(f) => f.to_string(),
                None => continue,
            };
            let rest: Vec<&str> = parts.collect();
            // Header line: `SFX flag Y count` (third field is Y/N and fourth
            // is the rule count). Checking the field count as well avoids
            // skipping a real rule whose `strip` happens to be `Y` or `N`.
            if rest.len() == 2 && matches!(rest[0], "Y" | "N") && rest[1].parse::<usize>().is_ok() {
                continue;
            }
            // Rule line: `SFX flag strip add condition`.
            let strip = rest.first().copied().unwrap_or("0");
            let add = rest.get(1).copied().unwrap_or("0");
            let condition = rest.get(2).copied().unwrap_or(".");
            let strip = if strip == "0" { "" } else { strip };
            let add = if add == "0" { "" } else { add };
            rules.push(AffixRule {
                flag,
                is_prefix: kind,
                strip: strip.to_string(),
                add: add.to_string(),
                condition: condition.to_string(),
            });
        }
        Self { rules }
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    pub fn len(&self) -> usize {
        self.rules.len()
    }

    /// Expand `stem` using the rules whose flag appears in `flags`.
    pub fn expand(&self, stem: &str, flags: &str) -> Vec<String> {
        let mut out = Vec::new();
        for rule in &self.rules {
            if !flag_matches(flags, &rule.flag) {
                continue;
            }
            if let Some(form) = rule.apply(stem) {
                out.push(form);
            }
        }
        out
    }
}

/// Whether the `.dic` flag field `flags` contains `flag` as a complete flag.
/// Single-character flags use Hunspell's default "short" format (a sequence
/// of characters), so membership is tested per character instead of by
/// substring; multi-character flags are compared as whole tokens.
fn flag_matches(flags: &str, flag: &str) -> bool {
    let mut chars = flag.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => flags.chars().any(|f| f == c),
        _ => flags.split([',', ' ']).any(|f| f == flag),
    }
}

/// Whether `c` is a letter participating in a spell-checked word.
/// Unicode letters keep words like `café` in one token, while CJK/Kana/
/// Hangul are excluded because they have no space-delimited boundaries and
/// would otherwise be flagged wholesale against Latin dictionaries.
fn is_word_char(c: char) -> bool {
    c.is_alphabetic() && !is_cjk(c)
}

/// Whether `c` is a CJK-family character excluded from spell-check tokens.
fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x3040..=0x30FF       // Hiragana, Katakana
            | 0x3400..=0x4DBF // CJK Extension A
            | 0x4E00..=0x9FFF // CJK Unified Ideographs
            | 0xAC00..=0xD7AF // Hangul Syllables
            | 0x1100..=0x11FF // Hangul Jamo
            | 0x3130..=0x318F // Hangul Compatibility Jamo
            | 0xF900..=0xFAFF // CJK Compatibility Ideographs
            | 0xFF66..=0xFF9F // Halfwidth Katakana
            | 0x20000..=0x2FA1F // CJK Extensions B-F, Compatibility Supplement
    )
}

/// Whether `c` marks an identifier context that disables spell checking.
fn is_ident_char(c: char) -> bool {
    is_word_char(c) || c.is_ascii_digit() || c == '_'
}

impl AffixRule {
    /// Apply this rule to `stem`, returning the derived form if it matches.
    fn apply(&self, stem: &str) -> Option<String> {
        if self.is_prefix {
            if !self.condition_matches(stem, true) {
                return None;
            }
            let rest = stem.strip_prefix(&self.strip)?;
            Some(format!("{}{}", self.add, rest))
        } else {
            if !self.condition_matches(stem, false) {
                return None;
            }
            let rest = stem.strip_suffix(&self.strip)?;
            Some(format!("{}{}", rest, self.add))
        }
    }

    /// Whether the condition matches the start (`at_start`) or end of `stem`.
    fn condition_matches(&self, stem: &str, at_start: bool) -> bool {
        let cond = self.condition.as_str();
        if cond == "." || cond.is_empty() {
            return true;
        }
        if at_start {
            match_condition_at(cond, stem, 0, true)
        } else {
            let chars: Vec<char> = stem.chars().collect();
            let cond_len = condition_width(cond);
            if chars.len() < cond_len {
                return false;
            }
            match_condition_at(cond, stem, chars.len() - cond_len, false)
        }
    }
}

/// Number of characters a condition pattern consumes (approximate).
fn condition_width(cond: &str) -> usize {
    let mut n = 0;
    let mut chars = cond.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '[' {
            n += 1;
            for c in chars.by_ref() {
                if c == ']' {
                    break;
                }
            }
        } else {
            n += 1;
        }
    }
    n
}

/// Match `cond` starting at character index `start` in `text` (forward).
fn match_condition_at(cond: &str, text: &str, start: usize, _at_start: bool) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let mut ti = start;
    let mut ci = cond.chars().peekable();
    while let Some(c) = ci.next() {
        if ti >= chars.len() {
            return false;
        }
        match c {
            '.' => ti += 1,
            '[' => {
                let negate = ci.peek() == Some(&'^');
                if negate {
                    ci.next();
                }
                let mut set = Vec::new();
                for c in ci.by_ref() {
                    if c == ']' {
                        break;
                    }
                    set.push(c);
                }
                let in_set = set.contains(&chars[ti]);
                if in_set == negate {
                    return false;
                }
                ti += 1;
            }
            other => {
                if chars[ti] != other {
                    return false;
                }
                ti += 1;
            }
        }
    }
    true
}

impl Dictionary {
    /// An empty dictionary (no words).
    pub fn empty() -> Self {
        Self::default()
    }

    /// The built-in English word list.
    pub fn builtin() -> Self {
        let mut dict = Self::default();
        for word in BUILTIN_WORDS.split_whitespace() {
            dict.insert(word);
        }
        for word in CODE_WORDS.split_whitespace() {
            dict.insert(word);
        }
        // Common contractions are stored with their apostrophe.
        for contraction in [
            "don't",
            "can't",
            "won't",
            "isn't",
            "aren't",
            "wasn't",
            "weren't",
            "hasn't",
            "haven't",
            "hadn't",
            "doesn't",
            "didn't",
            "couldn't",
            "shouldn't",
            "wouldn't",
            "it's",
            "that's",
            "there's",
            "what's",
            "let's",
            "i'm",
            "i've",
            "i'll",
            "i'd",
            "you're",
            "you've",
            "you'll",
            "we're",
            "we've",
            "they're",
            "they've",
            "he's",
            "she's",
            "isn't",
            "aren't",
        ] {
            dict.insert(contraction);
        }
        dict
    }

    /// Built-in words plus external dictionaries found on the system.
    pub fn load_default() -> Self {
        let mut dict = Self::builtin();
        let dir = Config::config_dir().join("spell");
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_lowercase())
                    .unwrap_or_default();
                if matches!(ext.as_str(), "dic" | "txt") {
                    let _ = dict.load_file(&path);
                }
            }
        }
        let _ = dict.load_file(&Config::config_dir().join("spell.txt"));
        for path in [
            "/usr/share/dict/words",
            "/usr/share/dict/american-english",
            "/usr/share/hunspell/en_US.dic",
            "/usr/share/myspell/dicts/en_US.dic",
        ] {
            let _ = dict.load_file(Path::new(path));
        }
        dict
    }

    /// Load a plain word list or a Hunspell `.dic` file into this dictionary.
    /// For `.dic` files, a sibling `.aff` file (same stem) is used to expand
    /// inflected forms when present.
    pub fn load_file(&mut self, path: &Path) -> std::io::Result<()> {
        let text = fs::read_to_string(path)?;
        // Use the sibling `.aff` for both `.dic` and `.txt` dictionaries so
        // flagged entries expand consistently (as documented above).
        let aff_path = path.with_extension("aff");
        let rules = fs::read_to_string(&aff_path)
            .map(|t| AffixRules::parse(&t))
            .unwrap_or_default();
        if rules.is_empty() {
            self.load_words(&text);
        } else {
            self.load_dic(&text, &rules);
        }
        Ok(())
    }

    /// Parse a Hunspell `.dic` document, expanding affixed forms with `rules`.
    pub fn load_dic(&mut self, text: &str, rules: &AffixRules) {
        for (index, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            // Hunspell dictionaries start with the number of entries.
            if index == 0 && line.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let (word, flags) = match line.split_once('/') {
                Some((w, f)) => (w.trim(), f.trim()),
                None => (line.split(['\t', ' ']).next().unwrap_or(""), ""),
            };
            if word.is_empty()
                || !word
                    .chars()
                    .all(|c| c.is_alphabetic() || c == '\'' || c == '-')
            {
                continue;
            }
            let stem = word.replace('’', "'").to_lowercase();
            self.words.insert(stem.clone());
            if !flags.is_empty() && !rules.is_empty() {
                for form in rules.expand(&stem, flags) {
                    self.words.insert(form);
                }
            }
        }
    }

    /// Parse word-list text (plain list or Hunspell `.dic` format).
    pub fn load_words(&mut self, text: &str) {
        for (index, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            // Hunspell dictionaries start with the number of entries.
            if index == 0 && line.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let word = line.split(['/', '\t', ' ']).next().unwrap_or("");
            if word.is_empty() {
                continue;
            }
            // Skip entries with affix markers or non-word characters.
            if word
                .chars()
                .all(|c| c.is_alphabetic() || c == '\'' || c == '-')
            {
                self.insert(&word.replace('’', "'"));
            }
        }
    }

    /// Add one word (normalized to lowercase).
    pub fn insert(&mut self, word: &str) {
        let word = word.trim().to_lowercase();
        if !word.is_empty() {
            self.words.insert(word);
        }
    }

    /// Number of known words.
    pub fn len(&self) -> usize {
        self.words.len()
    }

    /// Whether the dictionary contains no words.
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Whether `word` is spelled correctly (case-insensitive, possessive aware).
    pub fn is_correct(&self, word: &str) -> bool {
        let normalized = word.replace('’', "'");
        let lower = normalized.to_lowercase();
        if self.words.contains(&lower) {
            return true;
        }
        // Possessive forms (`dog's`, `dogs'`).
        if let Some(base) = lower.strip_suffix("'s")
            && self.words.contains(base)
        {
            return true;
        }
        if let Some(base) = lower.strip_suffix('\'')
            && self.words.contains(base)
        {
            return true;
        }
        // Short all-caps tokens are usually acronyms.
        normalized.chars().count() <= 4
            && normalized.chars().all(|c| !c.is_ascii_lowercase())
            && normalized.chars().any(|c| c.is_ascii_uppercase())
    }

    /// Byte ranges of misspelled words in `text`.
    pub fn misspelled(&self, text: &str) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        if self.words.is_empty() {
            return out;
        }
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let mut i = 0;
        while i < chars.len() {
            let (start, ch) = chars[i];
            if !is_word_char(ch) {
                i += 1;
                continue;
            }
            let preceded_by_ident = i > 0 && is_ident_char(chars[i - 1].1);
            let mut j = i + 1;
            while j < chars.len() {
                let c = chars[j].1;
                if is_word_char(c)
                    || ((c == '\'' || c == '’')
                        && j + 1 < chars.len()
                        && is_word_char(chars[j + 1].1))
                {
                    j += 1;
                } else {
                    break;
                }
            }
            let end = if j < chars.len() {
                chars[j].0
            } else {
                text.len()
            };
            let followed_by_ident = j < chars.len() && is_ident_char(chars[j].1);
            let word = &text[start..end];
            if !preceded_by_ident
                && !followed_by_ident
                && word.chars().count() >= 2
                && !self.is_correct(word)
            {
                out.push((start, end));
            }
            i = j;
        }
        out
    }

    /// Spelling suggestions ordered by edit distance, then alphabetically.
    pub fn suggest(&self, word: &str, limit: usize) -> Vec<String> {
        let original = word.replace('’', "'");
        let target = original.to_lowercase();
        let target_len = target.chars().count();
        let mut scored: Vec<(usize, String)> = Vec::new();
        for candidate in &self.words {
            let cand_len = candidate.chars().count();
            if cand_len.abs_diff(target_len) > 2 {
                continue;
            }
            let dist = damerau_levenshtein(&target, candidate, 2);
            if dist <= 2 {
                scored.push((dist, candidate.clone()));
            }
        }
        scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        scored.truncate(limit);
        scored
            .into_iter()
            .map(|(_, candidate)| apply_case(&candidate, &original))
            .collect()
    }
}

/// Mimic the capitalisation of the original token.
fn apply_case(word: &str, original: &str) -> String {
    let letters: Vec<char> = original.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.is_empty() {
        return word.to_string();
    }
    if letters.len() > 1 && letters.iter().all(|c| !c.is_ascii_lowercase()) {
        return word.to_uppercase();
    }
    let mut alpha = original.chars().filter(|c| c.is_alphabetic());
    let first_upper = alpha
        .next()
        .map(|c| c.is_ascii_uppercase())
        .unwrap_or(false);
    let rest_lower = alpha.all(|c| !c.is_ascii_uppercase());
    if first_upper && rest_lower {
        let mut chars = word.chars();
        return match chars.next() {
            Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
            None => String::new(),
        };
    }
    word.to_string()
}

/// Bounded Damerau-Levenshtein distance (returns `max + 1` when exceeded).
fn damerau_levenshtein(a: &str, b: &str, max: usize) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.len().abs_diff(b.len()) > max {
        return max + 1;
    }
    let mut prev2 = vec![0usize; b.len() + 1];
    let mut prev = (0..=b.len()).collect::<Vec<_>>();
    for i in 1..=a.len() {
        let mut cur = vec![0usize; b.len() + 1];
        cur[0] = i;
        let mut row_min = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut val = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                val = val.min(prev2[j - 2] + 1);
            }
            cur[j] = val;
            row_min = row_min.min(val);
        }
        if row_min > max {
            return max + 1;
        }
        prev2 = prev;
        prev = cur;
    }
    prev[b.len()]
}

/// The word containing `char_index` in `text`, as `(start_char, end_char, word)`.
/// Character offsets are relative to `text`.
pub fn word_at(text: &str, char_index: usize) -> Option<(usize, usize, &str)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i].1;
        if !is_word_char(ch) {
            i += 1;
            continue;
        }
        let byte_start = chars[i].0;
        let mut j = i + 1;
        while j < chars.len() {
            let c = chars[j].1;
            if is_word_char(c)
                || ((c == '\'' || c == '’') && j + 1 < chars.len() && is_word_char(chars[j + 1].1))
            {
                j += 1;
            } else {
                break;
            }
        }
        if char_index >= i && char_index <= j {
            let byte_end = if j < chars.len() {
                chars[j].0
            } else {
                text.len()
            };
            return Some((i, j, &text[byte_start..byte_end]));
        }
        i = j;
    }
    None
}

/// The process-wide default dictionary (loaded once on first use).
pub fn default_dictionary() -> &'static Dictionary {
    static DICT: OnceLock<Dictionary> = OnceLock::new();
    DICT.get_or_init(Dictionary::load_default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_accepts_common_words() {
        let d = Dictionary::builtin();
        assert!(d.is_correct("the"));
        assert!(d.is_correct("The"));
        assert!(d.is_correct("WORLD"));
        assert!(d.is_correct("hello"));
        assert!(d.is_correct("dog's"));
        assert!(!d.is_correct("helo"));
    }

    #[test]
    fn finds_misspelled_ranges() {
        let d = Dictionary::builtin();
        let text = "This sentense has a helo in it";
        let ranges = d.misspelled(text);
        let words: Vec<&str> = ranges.iter().map(|&(s, e)| &text[s..e]).collect();
        assert_eq!(words, vec!["sentense", "helo"]);
    }

    #[test]
    fn skips_identifiers_and_acronyms() {
        let d = Dictionary::builtin();
        assert!(d.misspelled("foo_bar123 ABC x").is_empty());
        assert!(d.misspelled("fn main() { let x = 1; }").is_empty());
    }

    #[test]
    fn suggests_close_words() {
        let d = Dictionary::builtin();
        let suggestions = d.suggest("helo", 5);
        assert!(suggestions.iter().any(|s| s == "hello"), "{suggestions:?}");
        let suggestions = d.suggest("Sentense", 5);
        assert!(
            suggestions.iter().any(|s| s == "Sentence"),
            "{suggestions:?}"
        );
    }

    #[test]
    fn finds_word_at_cursor() {
        assert_eq!(word_at("hello world", 1), Some((0, 5, "hello")));
        assert_eq!(word_at("hello world", 7), Some((6, 11, "world")));
        assert_eq!(word_at("don't stop", 3), Some((0, 5, "don't")));
        assert_eq!(word_at("  ...  ", 2), None);
    }

    #[test]
    fn loads_hunspell_dic() {
        let mut d = Dictionary::empty();
        d.load_words("2\ncolour\ncolourful/D\n");
        assert!(d.is_correct("colour"));
        assert!(d.is_correct("colourful"));
        assert_eq!(d.len(), 2);
    }

    #[test]
    fn affix_rules_expand_suffixes() {
        // A trimmed-down Hunspell .aff with suffix rules (en_US style).
        let aff = "\
SFX D Y 4
SFX D 0 d e
SFX D y ied [^aeiou]y
SFX D 0 ed [^ey]
SFX D 0 ed [aeiou]y
";
        let rules = AffixRules::parse(aff);
        assert_eq!(rules.len(), 4);
        let mut d = Dictionary::empty();
        // `play` -> played; `try` -> tried; `love` -> loved.
        d.load_dic("3\nplay/D\ntry/D\nlove/D\n", &rules);
        assert!(d.is_correct("play"), "stem");
        assert!(d.is_correct("played"), "play+ed");
        assert!(d.is_correct("tried"), "try->ied");
        assert!(d.is_correct("loved"), "love+d");
    }

    #[test]
    fn affix_rules_expand_prefixes() {
        let aff = "\
PFX R Y 1
PFX R 0 re .
";
        let rules = AffixRules::parse(aff);
        let mut d = Dictionary::empty();
        d.load_dic("1\nbuild/R\n", &rules);
        assert!(d.is_correct("build"));
        assert!(d.is_correct("rebuild"));
    }

    #[test]
    fn affix_condition_negation() {
        // `[^aeiou]y` must not match a vowel before y (e.g. `play`).
        let aff = "SFX D Y 1\nSFX D y ied [^aeiou]y\n";
        let rules = AffixRules::parse(aff);
        assert_eq!(rules.expand("try", "D"), vec!["tried"]);
        assert!(rules.expand("play", "D").is_empty());
    }

    #[test]
    fn unicode_words_keep_accents_in_one_token() {
        let mut d = Dictionary::empty();
        d.load_words("café\nun\n");
        assert!(d.is_correct("café"));
        assert!(d.is_correct("Café"));
        assert!(d.misspelled("un café").is_empty());
        let ranges = d.misspelled("caféx");
        assert_eq!(ranges, vec![(0, "caféx".len())]);
        // CJK text is not flagged as misspelled.
        assert!(d.misspelled("日本語のテスト").is_empty());
        assert_eq!(word_at("café", 2), Some((0, 4, "café")));
    }

    #[test]
    fn affix_rule_with_y_strip_is_not_treated_as_header() {
        let aff = "SFX D Y 1\nSFX D Y ied Y\n";
        let rules = AffixRules::parse(aff);
        assert_eq!(rules.len(), 1);
        assert_eq!(rules.expand("tY", "D"), vec!["tied"]);
    }

    #[test]
    fn affix_flags_match_as_whole_flags() {
        let aff = "SFX AB Y 1\nSFX AB 0 s .\n";
        let rules = AffixRules::parse(aff);
        let mut d = Dictionary::empty();
        // `ABC` contains the substring `AB` but not the flag `AB` as a token.
        d.load_dic("1\ncat/ABC\n", &rules);
        assert!(d.is_correct("cat"));
        assert!(!d.is_correct("cats"));
        let mut d = Dictionary::empty();
        d.load_dic("1\ndog/AB\n", &rules);
        assert!(d.is_correct("dogs"));
        let mut d = Dictionary::empty();
        d.load_dic("1\nbird/AB,CD\n", &rules);
        assert!(d.is_correct("birds"));
    }

    #[test]
    fn txt_dictionary_uses_sibling_aff_flags() {
        let dir = std::env::temp_dir().join(format!("npp-spell-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let aff = dir.join("custom.aff");
        let txt = dir.join("custom.txt");
        fs::write(&aff, "SFX D Y 1\nSFX D 0 ed .\n").unwrap();
        fs::write(&txt, "play/D\n").unwrap();
        let mut d = Dictionary::empty();
        d.load_file(&txt).unwrap();
        assert!(d.is_correct("play"));
        assert!(d.is_correct("played"));
        let _ = fs::remove_dir_all(&dir);
    }
}
