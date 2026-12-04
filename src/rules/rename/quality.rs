//! Standalone candidate-string quality gate.
//!
//! Every string extracted by the heuristic matchers passes through this module
//! before formatting. The gate is deliberately pure: it takes only `&str` and
//! never inspects ASTs, semantic models, Lua keywords, or rename conflicts. It
//! answers one question: is this text shaped like a plausible source identifier?
//!
//! Structural checks reject empty, non-ASCII, over-long, punctuation-heavy,
//! separator-heavy and digit-obfuscated input. Lexical checks reject hashes,
//! keyboard/alphabet runs, repeated shapes, homoglyph runs and short lookalike
//! names. Long alphabetic tokens are then scored against a compact third-order
//! character model calibrated from a standard English word list and checked
//! against the three local Lua/Luau corpora. The scorer is intentionally
//! conservative: it only rejects a token when it has no familiar trigram, or
//! when several rare letters coincide with a low score. Clean Roblox terms,
//! Lua abbreviations and technical compounds therefore pass even when they are
//! not dictionary words.

use std::cmp::Ordering;

/// Longest accepted candidate before tokenization.
const MAX_LENGTH: usize = 64;
/// A candidate must contain at least two ASCII letters.
const MIN_LETTERS: usize = 2;
/// More than two consecutive digits is an obfuscated-number marker.
const MAX_DIGIT_RUN: usize = 2;
/// Plausibility scoring starts at this many letters.
const NGRAM_MIN_LETTERS: usize = 7;
/// A low score needs at least this many rare letters to reject.
const NGRAM_MIN_RARE: usize = 2;
/// Weighted-score threshold in hundredths (`35` means `0.35`).
const NGRAM_LOW_SCORE: u32 = 35;

/// Letters that are uncommon enough to strengthen a low plausibility score.
const RARE_LETTERS: &[u8] = b"jqxzw";
/// Keyboard rows and their reversals for mash detection.
const KEYBOARD_ROWS: [&str; 6] = [
    "qwertyuiop",
    "asdfghjkl",
    "zxcvbnm",
    "poiuytrewq",
    "lkjhgfdsa",
    "mnbvcxz",
];
/// Alphabet directions for sequence detection.
const ALPHABET_FORWARD: &str = "abcdefghijklmnopqrstuvwxyz";
const ALPHABET_REVERSE: &str = "zyxwvutsrqponmlkjihgfedcba";

// Compact third-order character model calibrated offline from a standard
// English word list plus the real lookup, attribute and require strings sampled
// from `the-luau-stack.parquet`, `roblox-luau-corpus.parquet` and
// `the-stack-dedup-lua.parquet`. The three constants are disjoint frequency
// buckets (strong, medium, weak) sorted lexicographically so the gate can use a
// binary search. This is a clean-room table: no Nostril code or data was used.
const STRONG_TRIGRAMS: &str = concat!(
    "abiablaceachaciackactadeadiageainalaalealiallaloameamianaancandaneanganianoansantaphapparaarcard",
    "areariarmartaryaseasiassastataateathatiatoautayeberbilblebrabricalcancarcatceacencerchachechicho",
    "chrciacolcomconcopcorcoucracrecricroctictoculdaedebdenderdesdiadicdindisdledrodsteadeareatebreco",
    "ectediedseftelaeleeliellelyemaemeemiemoenaencendeneenienoensenteouephepiepleraercereergeriermern",
    "eroerrerserterveryesiessestetaeteethetietreveextferficforfulgengerghtgicginglygraguihalhanharhea",
    "helhemhenherhichilhinhiphisholhonhorhouhrohumhypialianiatiblicaiceiciickicoidaideidiienifiighike",
    "ileiliillimeimpinaincindineinginiinoinsintioniouisciseishismistitaiteithitiityiumiveizaizekerkin",
    "laclanlarlaslatlayldelealecledleflenlerlesletlialiclidligliklinlislitlizllallellillollylocloglor",
    "losmalmanmarmatmenmermetmicminmismitmonmornalnarnatncenchncondendinernesnetngenglnianicninnisnit",
    "noinonnsensinstntantenthntintontrocaoceochockodeodiogeogiogroidolaoleoliolloloolyomaomeomiomoomp",
    "omyonaoncondoneongonionoonsontoodootopeophopiopooraoreoriorkormoroorsortoryoseosiostoteothotioto",
    "ounousoutovepacpalpanparpatpenperphaphephiphophypicpinplapleplipolporposprepriproptiquaquequirab",
    "racradragralramranrapratrchrearecredrelremrenrepresretriaricridrigrinrioriprisritrmarocrolromron",
    "rooroprosrotroursortertirunrvisalscoscrsemsensershashishosinsiosissitsnespaspespispossessistaste",
    "stistostrsubsuptabtaltantartattedteltentertesthathethithothrtiatictiltintiotistittivtletomtontop",
    "tortratretritrotteturtypulaultumaunauncunduniunpunsuntupeuraureuriuseustutivelvenvervicworyerype",
);

const MEDIUM_TRIGRAMS: &str = concat!(
    "abaabeaboacaaccacoacracuadaaddadoadraeraffaftagaaggagiagnagoagrailairakeakialcalgalkalmalnalpalt",
    "alualyamaambammamoampankannanuapaapeapiapoaptarbargarkarlarnaroarparrarsascashasmasoaspatcatratt",
    "atuaudaugaulaurausavaaveaviaxibacbalbanbarbasbatbeabedbelbenbesbiabicbinbiobisbitblablibloblyboa",
    "bolbonbooborboubrebrobstbulburbusbutcabcaccamcapcascedcelceocepcescetchlchnchuchycidcilcinciocip",
    "circiscitckecklclaclecliclocoacoccodcoecoicoscotcrucryctactectrctucumcurcuscutcyscytdabdacdaldan",
    "dardatddldeadecdeddefdeldemdepdetdgediedifdigdiodipditdiudivdlydnedocdoldomdondordosdowdradredri",
    "ducduleabeaceaeeakealeameaneasebaebeeboebuecaeceechecieckecrecuedaedeedlednedoedredueedeeleeneep",
    "eereffefiefuegaegeegiegregueheeineiseldeloembempengennenueoleopepaepeepoepreptequerberderferherl",
    "erperuerwesceseeshesoespesuetoetteudeumeureutevaeviewaewoexaexcexiexpfacfecffeffifflfiefigfilfin",
    "firfisflaflefloflufolfrafrefrifroftaftsfusgalgamgangargasgatgeagedgelgeogesgetggegiagiogisgitgla",
    "glegliglogmagnagnegnogongregrigroguaguegulhabhaehaghamhaphashathechedheeheoheshethiahidhiohirhit",
    "hlehlohnehobhochodhomhoohophoshothrahrehrihthhtshurhushydhylhyshytiabiaciariasibeibiibrichicrics",
    "icticuidoidriedieriesietifeiffifoifyigaigeigiigniguilailoilsilyimaimbimiimmimoinfinkinninpinuinv",
    "ioliomiopioriosiotipaipeiphipiiplipoippiptiraircireiriiroirrisaisiisoispissitoitrittituivaivijec",
    "jefkedkenketkleksplabladlaelaglailamlaplauleelegleilemleolepleuliblieliflimliolipllulneloaloblod",
    "loilomlonlooloplotloulowlphlteltilualucluelumlurluslutlvelyclyplysmacmagmaimakmasmbambembimblmbo",
    "mbrmedmelmesmiamidmilmmammemmimmomodmogmolmopmosmotmoumpampemphmplmpomprmulmunmusnabnacnadnaenag",
    "namnannapnasncancinclncrnctncuncyndandlndondrnduneanecnednelnemnenneonepneunexnfenfinfongangingn",
    "ngongrngsngunidnifnimnioniznlenlinmennannenninocnodnognolnomnopnornosnotnounprnpunqunrensanscnsh",
    "nsonspnsuntlntsntunumnvenvioadoaroatobaobiobloccociocoocroctocuocyodaodooduodyoffogaoglogyoinois",
    "okeoldoltoluombommonfonnonponvonyoofookooloomoonopaoploppopropsoptopyorborcordorgornorporrosaosc",
    "osoospossotaotpotrottotyougoulourovaovioweownoxioxypaspeapecpedpelpespetphrphtpiapidpiepilpirpis",
    "pitploplupodpoiponpoppotppeppippoprapsepsipsypteptopulpurputpyrrafrairarrasravrbarbirborcercirco",
    "rcurdarderdirebreerefregrehreireorerrevrgargergirgurharherhirhoribrierifrilrimriurivrizrkerksrle",
    "rlirlyrmermirmornarnerniroarobrodrofrogroirorrovrowrphrporrarrerrhrrirrorryrsarsershrsirstrtarth",
    "rucrumrusrvarveryssabsacsansarsatsauscasceschsciscuseasecsedselsepsessetseusheshlsiasibsicsidsig",
    "silsimsivskeskislaslislysmasmismosocsolsomsonsopsorsousphsplsprsqussassosthstlstustysulsursycsym",
    "syntactagtaitamtaptastchteatecteetemteotettextfuthuthytibtidtietiftigtimtiptiztlitlytnetoctogtoi",
    "toltootostottoutpatrutrytsetshttattittotuatubtultumtuntustwetylualuaruatubeubiubsuchuciuckuctude",
    "udiudouenuffughuiluinuisuitulduleuliulluloulpumbumeumiumpunbuneunfungunhunlunmunnunounrunwuppurg",
    "urnurourrursushusiuslusnutauteuthutoutsuttvalvanvarvatvesviavidvinvisvitvolwarwayweaweewelwerwhi",
    "winwiswitwooxtryanychycoydrylayleyliyllyloymaympynayphypoyriyroysiystyteythytiytozatzedzerzinzoo",
);

const WEAK_TRIGRAMS: &str = concat!(
    "aalaapabbabdabrabsabuabyaclacqacsacyadbadfadgadhadjadladmadnadsaduadvadwadyaeaaecaedaegaeiaelaem",
    "aenaeoaesaetaeuafaafeafiaflafoafragdaghaglagmagsaguagyahaaheahiahmahoahuahyaiaaicaidaigaikaimaio",
    "aisaitajaajoakaakhakoakuakyalbaldalfalhalralsalvalwamlamnamsamuamyanbanfanhanjanlanqanwanyanzaor",
    "aplapnaprapsapuapyaquarfarharqaruarvarwasaaskaslasnasqasuasyatbatfatlatmatsatwatyaubaucaumaunaup",
    "auxavoawaawbaweawfawiawkawlawnawsaxaaxeaxoaxyayaaybayfayiaylaymaynayoaysaywazaazeaziazoazuazyazz",
    "babbadbaebagbahbaibakbambapbaubaybbabbebbibblbbobbrbbybcabcobdebdibdobdubebbecbeebefbegbehbeibem",
    "bepbetbevbewbhabhebhobibbidbiebifbigbimbipbirbiubivbjebjublubmabmebmibnabobbocbodbogbohboibombop",
    "bosbotbovbowboxboybprbrubrybscbsebsibsobsubtabtebtibtrbtububbucbudbufbugbuibumbunbvebvibylbyrbys",
    "bytcadcaecafcagcahcaicakcaucavcayccaccecchccicclccoccrccuccycebcecceecefceicemceucewchbchcchdchf",
    "chkchmchpchschtchwcibcicciecifcigcimciucivcizckackbckcckdckfckgckhckickmcknckockpckrckscktckwcky",
    "cluclycmdcmpcnecnicnocobcofcogcohcoocovcowcoxcquctfctlctnctscttctycuacubcuccudcuicuncuocupcyacyc",
    "cygcylcymcyncyocypcyrdaddagdaidamdapdasdaudavdawdaydazdbadbedbodcadcoddaddeddiddoddydeedegdehdei",
    "deodeudevdewdexdfadfidfodfudgidhadhedhodibdiddiidikdildimdirdizdjudladlidlodmadmedmidmodoadobdod",
    "doedofdogdohdoidoodopdotdoudovdoxdpadrudrydsedshdsidsmdsodspdthduadubduedumdunduodupdurdusdutdva",
    "dvedvidwadwedwidwodygdyidyldymdyndypdysdyteafeageapeaueaveawebbebieblecceclecyedbedceddedfedgedm",
    "edwedyeebeeceefeeieekeemeeseeteeveeweezefaefeeflefoefreggeglegmegnegoegyehaehiehoehuehyeiaeiceid",
    "eifeigeileimeioeireiteiveizejaejeejoejuekaekeekieknelbelcelfelhelkelmelpelselteluelvelwemmemnems",
    "emuemyenbenfenhenjenkenlenmenrenvenwenyenzeoaeobeoceodeofeogeoieomeoneoreoseoteppepsepuerjerkesa",
    "esbesfeskeslesmesnesqesreswesyetbetcetfetgetletmetnetpetsetuetwetyeuceugeuleuneupeusevoeweewhewi",
    "ewlewrewsexeexhexoexsexuexyeyaeybeyeeyieyleymeysezeeziezofabfadfagfaifalfamfanfarfasfatfaufavfea",
    "fedfeefeifelfemfenfesfetfeuffaffoffrffsffuffyfiafibfidfitfixfliflyfocfogfoifonfoofosfoufowfoxfru",
    "fscfstftefthftiftlftyfucfugfumfunfurfutfyigabgacgadgaegaggaigapgaugazgbogdagdogebgecgeegefgehgei",
    "gemgepgeugewgfuggaggigglggrggyghaghbgheghighlghogibgidgiegifgiggilgimgirgiugivgizglugmegmigmogni",
    "goagobgocgodgoegoggoigolgomgoogopgorgosgotgougovgrugsbgsegstgthgumgungurgusgutgwagwogymgyngypgyr",
    "hachadhafhaihakhauhavhawhayhazhbohcohebhefhegheihepheuhevhewhexhfihfuhhohibhiehifhighiihikhimhiu",
    "hivhizhlahlihlyhmahmehmihmohnahnihnohoahoehoghoihokhovhowhoxhprhruhryhshhsohsthtahtehtfhtghtihtl",
    "htmhtnhtthtyhuahubhuchudhughuihulhunhuthwahwehwihwohyahybhychyehyghymhynhyohyriadiaeiagiahiamiap",
    "iaviazibaibbiboibsibuicciclicnicyiddidgidlidnidsiduidyieciefiegiehieliemieuieviewifaifliftifuigg",
    "igligmigoigrigsihaiheihiihoihyiidiiniitikaikiikoilbilcildilfilhilkilmilpiltiluilvilwimlimnimsimt",
    "imuimyinbinhinjinlinminqinrinwinxinyioaiobiociodioeiofiogioiiovioxipmipripsipuipyiquirdirgirkirl",
    "irmirnirpirsirtiruiryisbisdisfisgisjiskislisnisqisrisuisyitcitfitlitmitnitsitziuriusivoiwaiwiixa",
    "ixeixiixtiyaiziizoizzjacjagjamjanjapjarjasjerjesjewjinjobjocjohjoijoljonjorjoujoyjsojudjugjuljum",
    "junjurjusjutjuvkabkadkagkaikalkamkankarkaskatkbokcokdokeakebkeekelkemkepkeskewkeykfikfukhakhekho",
    "kiakickidkiekilkimkipkirkiskitklaklikloklykmaknaknekniknokolkomkonkorkoskotkoukpakrakrekrikrokse",
    "kshksiksmksokstktokulkumkunkupkurkwakwikwokylkyrlahlaklallavlawlaxlazlbalbelbilbolbulcalcelchlci",
    "lcolculdaldildlldoldrldsleblehlellevlewlexleylfalfelfilfllfolfrlfulgalgelgilgolgrlhalhelholiilil",
    "liqlirliulivlixlkalkelkilkyllbllfllhllmllnllsllwlmalmelmilmolmulnaloeloflohloklolloqlovloxloyloz",
    "lpalpelpilpolprlrolsalselshlsilsllsmlsolsplstlsultalthltlltoltrltsltultylubludlugluiluklullunluo",
    "lupluvluxlvalvilvulwalwilwolyalyblydlyflyglyhlyilyllymlynlyolyrlytlyzmabmadmaemahmajmammapmaumax",
    "maymazmbnmbumchmcomeamecmeemefmegmeimemmeomepmewmfomfumibmiemifmigmihmimmiomipmirmiumivmixmizmle",
    "mlimlsmlymmummymnamnemnimnomoamobmocmoemohmoimokmommoomovmpimpsmptmpumpymsemshmsomstmtrmucmudmug",
    "mummupmurmutmuzmyamycmydmyemygmyimylmyomyrmysmytmyxnaanafnahnainaknaunavnawnaxnaznbanbenbinblnbo",
    "nbrnbundbndcndfndhndmndpndsndwndynebneenefnegnehneineqnevnewneynfanflnfrnfungbngdngfnghngmngpngt",
    "ngwngynhanhenhinhonhunhynibnienigniiniknilnipnirniunivnjanjenjonjunkankenkinklnknnksnktnkynlanlo",
    "nlunlynmanminmonmunnonnunnynoanobnoenofnohnoonovnownoxnpanpenphnpinplnponranrinronrunrynsfnsknsl",
    "nsmnsnnssnsvnswnsyntcntfntgntmntnntpntwntynuanubnucnudnuenufnuinulnunnuonupnurnusnutnvanvonwanwe",
    "nwinwonwrnyanycnyinylnymnzanzenzinzonzyoaboacoagoakoaloamoanoapoasoauobbobdobeobjoboobrobsobtobu",
    "obvocloddodgodlodrodsodwoeaoeboecoedoeioeloemoenoeooepoeroesoetoexofaofeofioflofoofroftofuoggogm",
    "ognogoogsoguohaoheohiohoohuohyoicoieoiloimoiooiroitojeokaokioklokooksokuokyolbolcolfolkolmolpols",
    "olvomcomfomlomnomsomuonbonhonjonkonlonmonqonronuonwonzoocoogooioopooroosoovoozopmopnopuoquorforh",
    "orloruorvorwoshoskosmosuosyotcotlotmotsotuotwouboucoudoumoupovoowaowbowdowfowhowiowlowmowpowsowt",
    "owwowyoxaoxeoxooyaoyeoyioyloysozeoziozoozypabpadpaepagpaipampappaupavpawpaypbapbopcopdapebpeepef",
    "pegpeipempeopeppeupewpexpezpfuphlphupifpigpikpimpiopippiupizpkiplypmapmepmopnepnopobpocpoepogpok",
    "pompoopoupowppapplpprppuppyprupsapshpsopstpsuptaptcptrptsptuptypubpucpudpugpuipumpunpuppuspwapwo",
    "pycpyepygpylpyopytquoraerahrajrakraoraurawraxrayrazrberblrbrrburcarclrcrrctrdlrdmrdnrdordrrdsrdu",
    "rdwrdyrejrekreqreurewrexreyrfarferfirflrforfrrfurghrglrgorgrrgyrhurhyrihriirikrirrixrjarjurkarki",
    "rklrlarldrlorlurmlrmsrmurmyrnbrnfrnlrnmrnornsrnuroerohrojrokroxroyrozrparperpgrpirplrprrptrpurqu",
    "rrprrurscrslrsmrsprsurswrtbrtfrtlrtmrtnrtortrrtsrturtwrtyruarubrudruerufrugruirulruprurrutrvorwa",
    "rwerwhrwirworyarybrycrygryirylrymrynryoryprytsadsaesafsagsaisaksamsapsassavsawsaxsaysbasbesbosbu",
    "sbysclscysdasdesdisdosebseesefsegsehseiseoseqsevsewsexseysfasfesfisfosfrsfusgrsgushbshfshmshnshr",
    "shtshushwshysiesifsipsirsiusixsizskaskuskyslesloslusmesmusnasnisnosnusoasobsodsoesofsogsoisoosos",
    "sotsovsowspcspsspuspysrcsresrossfsshsslssmssnsspsstssusswssystbstcstdstfstgstmstnstpstssttstvstw",
    "suasucsudsuesufsugsuisumsunsussutsvasveswasweswiswosylsypsyrsystadtaetaftahtaktautavtawtaxtaytba",
    "tbetbltbotbrtbutcatcltcotcrtdetditdotebteftegtehteitepteutevtewtfatfitfltfotgatgetgltgrthbthfthl",
    "thmthnthsthwtihtiktiqtirtiutlatlotlutmatmetmotnatoatobtodtoetoftohtoktovtowtoxtoytoztpltpotprtps",
    "tputsatsctsitsltsmtsotsptsststtsutswtsyttlttpttrttuttytuctudtuetuftuituotuptuttwatwitwotyatyctym",
    "tyotyrtystziuabuacuaduaguaiuakuamuanuasuauuavubaubbubcubdubfubgubhubjublubmuboubpubrubtubuubvuca",
    "uccuceuclucoucrucuudauddudgudlueauebuedueeuefuelueoueruesuetugaugeuggugiuglugmugnugouguuiauicuid",
    "uieuifuipuiruivuizukeukiulbulculfulgulkulmulnulsuluulvumlummumnumoumsumuumvunjunkunqunuunvunyuod",
    "uoruosuotuouupaupbupcupduphupiuplupouprupsuptupuurburcurdurfurkurlurmurpurturuurvuryusauscuskuso",
    "uspussusuusyutbutcutdutfutgutlutmutputrutuutwutyuveuviuxiuxouzzvabvacvadvagvaivamvapvasvauveavec",
    "vedvegvehveivemveovetvexveyvibvievifvigvilvimviovipvirvivvizvocvoivokvomvonvorvotvouvowvrsvulwab",
    "wadwafwagwaiwakwalwamwanwapwaswatwavwaxwbewbowdewebwedweiwenweswetwfuwhawhewhowibwicwidwifwigwil",
    "wimwirwlewliwlywmawnewniwnlwnswolwomwonwouwowwrawrewriwrowsewshwstwwoxacxagxalxamxanxasxatxcaxce",
    "xcixclxcoxcrxcuxecxedxemxenxerxhaxhixiaxicxidxilximxinxioxipxisxitxocxodxogxomxonxopxorxosxotxpa",
    "xpexpixplxpoxprxpuxtaxtextixtoxtsxtuxuaxurxusxycxygxylxysyabyacyagyakyalyamyaryasyatybaybeyboybr",
    "ycayceyciyclycnyctydaydeydiydoyeayedyelyemyenyesyetyfiyfoyfuygaygeygiyglygmygoygrygyyheyhoyinyis",
    "yityluylvylyymbymeymiymmymnymoymuymyyncyndyneyngyniynoyntyocyodyogyoiyokyolyomyonyopyoryosyotyou",
    "ypaypiypnyprypsyptypyyrayreyrmyrryrtyruysayscyseyshysmysoyspyssytaytryurywaywiywoyxiyxoyzayzeyzo",
    "zabzalzamzanzarzeazelzemzenziaziezilzimzitzlezoazoczogzoizolzomzonzopzorzoszotzygzymzzazzezzizzl",
);
/// A string that passed the quality gate, split into words for formatting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct QualityName {
    pub(crate) original: String,
    pub(crate) tokens: Vec<String>,
    pub(crate) separated: bool,
}

/// Validates `input` and tokenizes it, or fails closed.
///
/// The gate rejects empty or punctuation-only input, non-ASCII text, leading
/// digits or underscores, repeated separators, non-alphanumeric edges, long
/// digit runs, digit-heavy strings, hashes, obfuscated shapes, implausible
/// gibberish and extreme lengths. Clean identifiers such as `"MaxHealth"`,
/// `"AK-47"`, `"Left Arm"`, `"Inventory_v2"` and `"math_helpers"` pass.
pub(crate) fn inspect(input: &str) -> Option<QualityName> {
    let original = input.trim();
    if original.is_empty() || !original.is_ascii() || original.len() > MAX_LENGTH {
        return None;
    }

    let bytes = original.as_bytes();
    let first = *bytes.first()?;
    let last = *bytes.last()?;
    if !first.is_ascii_alphanumeric() || !last.is_ascii_alphanumeric() || first.is_ascii_digit() {
        return None;
    }
    if original.contains("__") || original.contains("--") || original.contains("  ") {
        return None;
    }

    let mut letters = 0_usize;
    let mut digits = 0_usize;
    let mut max_digit_run = 0_usize;
    let mut digit_run = 0_usize;
    let mut previous_separator = false;
    for &byte in bytes {
        if byte.is_ascii_alphabetic() {
            letters += 1;
            digit_run = 0;
            previous_separator = false;
        } else if byte.is_ascii_digit() {
            digits += 1;
            digit_run += 1;
            max_digit_run = max_digit_run.max(digit_run);
            previous_separator = false;
        } else if matches!(byte, b' ' | b'_' | b'-') {
            digit_run = 0;
            if previous_separator {
                return None;
            }
            previous_separator = true;
        } else {
            return None;
        }
    }

    if letters < MIN_LETTERS || max_digit_run > MAX_DIGIT_RUN || digits > letters {
        return None;
    }
    if is_hex_hash(original) || has_lookalike_trailing_one(original) {
        return None;
    }

    let tokens = tokenize(original);
    if tokens.is_empty() {
        return None;
    }
    for token in &tokens[..tokens.len() - 1] {
        if is_ascii_digits(token) {
            return None;
        }
    }
    if !tokens.iter().all(|token| token_is_plausible(token)) {
        return None;
    }

    Some(QualityName {
        original: original.to_owned(),
        tokens,
        separated: original
            .bytes()
            .any(|byte| matches!(byte, b' ' | b'_' | b'-')),
    })
}

/// Returns whether the compact spelling is a UUID/hash-like hexadecimal run.
fn is_hex_hash(text: &str) -> bool {
    let compact: Vec<u8> = text
        .bytes()
        .filter(|byte| byte.is_ascii_alphanumeric())
        .collect();
    compact.len() >= 8
        && compact.iter().filter(|byte| byte.is_ascii_digit()).count() >= 2
        && compact
            .iter()
            .all(|byte| byte.is_ascii_digit() || matches!(byte.to_ascii_lowercase(), b'a'..=b'f'))
}

/// Rejects a short all-lowercase `paypa1`-style homoglyph substitute.
///
/// A trailing `1` is commonly used for a final `l`. The check stays very
/// narrow so ordinary version suffixes such as `config1`, `player1` or
/// `Vector3` are unaffected: the alphabetic part must be five or six letters,
/// contain at least three vowels, repeat a letter and have an unfamiliar
/// trigram profile.
fn has_lookalike_trailing_one(text: &str) -> bool {
    text.split(|character: char| matches!(character, ' ' | '_' | '-'))
        .any(|segment| {
            if segment.is_empty()
                || !segment.bytes().all(|byte| byte.is_ascii_alphanumeric())
                || segment.bytes().any(|byte| byte.is_ascii_uppercase())
            {
                return false;
            }
            let skeleton_len = segment.trim_end_matches(|c: char| c.is_ascii_digit()).len();
            if skeleton_len < 5 || skeleton_len > 6 || &segment[skeleton_len..] != "1" {
                return false;
            }
            let skeleton = &segment[..skeleton_len];
            if !skeleton.bytes().all(|byte| byte.is_ascii_alphabetic()) {
                return false;
            }
            let vowels = skeleton
                .bytes()
                .filter(|byte| {
                    matches!(
                        byte.to_ascii_lowercase(),
                        b'a' | b'e' | b'i' | b'o' | b'u' | b'y'
                    )
                })
                .count();
            if vowels < 3 || !has_repeated_letter(skeleton) {
                return false;
            }
            let (total, count) = trigram_score(skeleton);
            count > 0 && total < count
        })
}

/// Returns whether an alphabetic token repeats one of its letters.
fn has_repeated_letter(text: &str) -> bool {
    let mut seen = [false; 26];
    for byte in text.bytes() {
        let index = usize::from(byte.to_ascii_lowercase() - b'a');
        if seen[index] {
            return true;
        }
        seen[index] = true;
    }
    false
}

/// Splits case boundaries, spaces, underscores and hyphens into words.
fn tokenize(input: &str) -> Vec<String> {
    let characters: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut current = String::new();

    for (index, character) in characters.iter().copied().enumerate() {
        if !character.is_ascii_alphanumeric() {
            push_token(&mut tokens, &mut current);
            continue;
        }

        let previous = index.checked_sub(1).map(|index| characters[index]);
        let next = characters.get(index + 1).copied();
        let boundary = match previous {
            None => false,
            Some(previous) if character.is_ascii_digit() => previous.is_ascii_alphabetic(),
            Some(previous) if character.is_ascii_uppercase() => {
                previous.is_ascii_lowercase()
                    || previous.is_ascii_digit()
                    || (previous.is_ascii_uppercase()
                        && next.is_some_and(|next| next.is_ascii_lowercase()))
            }
            Some(previous) => previous.is_ascii_digit(),
        };
        if boundary {
            push_token(&mut tokens, &mut current);
        }
        current.push(character);
    }

    push_token(&mut tokens, &mut current);
    tokens
}

fn push_token(tokens: &mut Vec<String>, current: &mut String) {
    if !current.is_empty() {
        tokens.push(std::mem::take(current));
    }
}

/// Returns whether one token is plausible enough to format.
fn token_is_plausible(token: &str) -> bool {
    if is_ascii_digits(token) {
        return true;
    }

    let lower = token.to_ascii_lowercase();
    let letters = lower
        .bytes()
        .filter(|byte| byte.is_ascii_alphabetic())
        .count();
    let digits = lower.len() - letters;

    if digits > 0 && letters > 0 {
        if is_hex_token(&lower) || has_alternating_hash(&lower) {
            return false;
        }
    }

    if letters == lower.len() {
        if is_hex_word(&lower)
            || has_repeated_shape(&lower)
            || has_keyboard_row(&lower)
            || has_alphabet_run(&lower)
        {
            return false;
        }
        if lower.len() >= NGRAM_MIN_LETTERS && !passes_plausibility(&lower) {
            return false;
        }
    }

    if letters >= 4
        && lower.len() >= 5
        && lower
            .bytes()
            .all(|byte| matches!(byte, b'i' | b'l' | b'1' | b'o' | b'0'))
    {
        return false;
    }

    true
}

fn is_ascii_digits(token: &str) -> bool {
    token.bytes().all(|byte| byte.is_ascii_digit())
}

/// Returns whether a token alternates between letters and digits enough to
/// look like a compact hash rather than a versioned name.
fn has_alternating_hash(token: &str) -> bool {
    token.len() >= 8
        && token
            .as_bytes()
            .windows(2)
            .filter(|pair| pair[0].is_ascii_digit() != pair[1].is_ascii_digit())
            .count()
            >= 4
}

fn is_hex_token(token: &str) -> bool {
    token.len() >= 6
        && token.bytes().any(|byte| byte.is_ascii_digit())
        && token
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte.to_ascii_lowercase(), b'a'..=b'f'))
}

fn is_hex_word(token: &str) -> bool {
    token.len() >= 8
        && token
            .bytes()
            .all(|byte| matches!(byte.to_ascii_lowercase(), b'a'..=b'f'))
}

fn has_repeated_shape(token: &str) -> bool {
    let bytes = token.as_bytes();

    let mut run = 1_usize;
    for pair in bytes.windows(2) {
        if pair[0] == pair[1] {
            run += 1;
            if run >= 5 {
                return true;
            }
        } else {
            run = 1;
        }
    }

    if bytes.len() >= 8 {
        for unit in 1..=bytes.len() / 3 {
            if bytes.len() % unit == 0
                && bytes
                    .chunks_exact(unit)
                    .all(|chunk| chunk == &bytes[..unit])
            {
                return true;
            }
        }
    }

    false
}

fn has_keyboard_row(token: &str) -> bool {
    let bytes = token.as_bytes();
    KEYBOARD_ROWS.iter().any(|row| {
        row.as_bytes()
            .windows(5)
            .any(|window| bytes.windows(5).any(|candidate| candidate == window))
    })
}

fn has_alphabet_run(token: &str) -> bool {
    let bytes = token.as_bytes();
    ALPHABET_FORWARD
        .as_bytes()
        .windows(5)
        .chain(ALPHABET_REVERSE.as_bytes().windows(5))
        .any(|window| bytes.windows(5).any(|candidate| candidate == window))
}

fn passes_plausibility(token: &str) -> bool {
    let (total, count) = trigram_score(token);
    if total == 0 || count == 0 {
        return false;
    }
    let rare = token
        .bytes()
        .filter(|byte| RARE_LETTERS.contains(byte))
        .count();
    !(total * 100 < count * NGRAM_LOW_SCORE && rare >= NGRAM_MIN_RARE)
}

/// Sums the weighted trigram score and returns `(weighted sum, trigram count)`.
fn trigram_score(token: &str) -> (u32, u32) {
    let bytes = token.as_bytes();
    let mut total = 0_u32;
    let mut count = 0_u32;
    for window in bytes.windows(3) {
        if window.iter().all(|byte| byte.is_ascii_alphabetic()) {
            let trigram = [
                window[0].to_ascii_lowercase(),
                window[1].to_ascii_lowercase(),
                window[2].to_ascii_lowercase(),
            ];
            total += trigram_weight(trigram);
            count += 1;
        }
    }
    (total, count)
}

fn trigram_weight(trigram: [u8; 3]) -> u32 {
    if contains_trigram(STRONG_TRIGRAMS, trigram) {
        3
    } else if contains_trigram(MEDIUM_TRIGRAMS, trigram) {
        2
    } else if contains_trigram(WEAK_TRIGRAMS, trigram) {
        1
    } else {
        0
    }
}

fn contains_trigram(table: &str, trigram: [u8; 3]) -> bool {
    let bytes = table.as_bytes();
    let mut low = 0_usize;
    let mut high = bytes.len() / 3;
    while low < high {
        let middle = low + (high - low) / 2;
        let start = middle * 3;
        match bytes[start..start + 3].cmp(&trigram) {
            Ordering::Less => low = middle + 1,
            Ordering::Greater => high = middle,
            Ordering::Equal => return true,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_table(table: &str, expected: usize) {
        assert_eq!(table.len(), expected * 3);
        assert!(table.bytes().all(|byte| byte.is_ascii_lowercase()));
        let grams: Vec<&[u8]> = table.as_bytes().chunks_exact(3).collect();
        assert!(grams.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn trigram_tables_are_sorted_and_well_formed() {
        assert_table(STRONG_TRIGRAMS, 512);
        assert_table(MEDIUM_TRIGRAMS, 1024);
        assert_table(WEAK_TRIGRAMS, 2560);
    }

    #[test]
    fn tokenizes_case_and_separators() {
        assert_eq!(
            tokenize("UIListLayout"),
            vec!["UI".to_owned(), "List".to_owned(), "Layout".to_owned()]
        );
        assert_eq!(tokenize("CFrame"), vec!["C".to_owned(), "Frame".to_owned()]);
        assert_eq!(
            tokenize("humanoid.WalkSpeed"),
            vec!["humanoid".to_owned(), "Walk".to_owned(), "Speed".to_owned()]
        );
        assert_eq!(
            tokenize("A-Chassis Tune"),
            vec!["A".to_owned(), "Chassis".to_owned(), "Tune".to_owned()]
        );
    }

    #[test]
    fn accepts_clean_real_world_identifiers() {
        for accepted in [
            "MaxHealth",
            "math_helpers",
            "UIListLayout",
            "CFrame",
            "Vector3",
            "UDim2",
            "Color3",
            "Inventory_v2",
            "myModule_helper",
            "my_player",
            "WalkSpeed",
            "PlayerScripts",
            "HumanoidRootPart",
            "ReplicatedStorage",
            "FindFirstChild",
            "CurrentCamera",
            "DataStoreService",
            "UserInputService",
            "ScreenGui",
            "NoClip",
            "obby",
            "Gizmo",
            "goodbye",
            "property",
            "CPPCLS",
            "SNDMSG",
            "LPCSTR",
            "btn",
            "plr",
            "cfg",
            "txt",
            "id",
            "hp",
            "ui",
            "ffi",
            "luaL_newstate",
            "LUA_VERSION",
            "LuaJIT",
            "luajit",
            "mysql",
            "nginx",
            "sqlite",
            "openssl",
            "libuv",
            "xmlhttp",
            "bunchofwords",
            "ioFlXFndrInfo",
            "DMEcalPreshowerDigis",
            "AK-47",
            "A-Chassis Tune",
            "Left Arm",
            "ID",
        ] {
            assert!(inspect(accepted).is_some(), "`{accepted}` must pass");
        }
    }

    #[test]
    fn rejects_structural_failures() {
        for rejected in [
            "",
            "   ",
            "!!!",
            "1",
            "A",
            "v2",
            "v12",
            "q1",
            "123Part",
            "_KNoClip",
            "__sb_source",
            "ReactFiber.new",
            "fromClient-",
            "a--b",
            "a  b",
            "SCP-079_1",
            "L_16_forvar2",
            "C7A2",
            "FindPartsInRegion3WithWhiteList",
        ] {
            assert!(inspect(rejected).is_none(), "`{rejected}` must be rejected");
        }

        assert!(inspect(&"a".repeat(MAX_LENGTH + 1)).is_none());
        assert!(inspect("admin\u{200b}").is_none());
        assert!(inspect("аdmin").is_none());
        assert!(inspect("ｆａｋｅ").is_none());
    }

    #[test]
    fn rejects_hashes_obfuscation_and_mashes() {
        for rejected in [
            "acb227",
            "deadbeef",
            "deadbeef01",
            "feedface",
            "CAFEBABE",
            "a1b2c3d4e5",
            "f0e1d2c3b4a5",
            "ab12cd34ef56",
            "c3f9a7b1d8e2",
            "9f86d081",
            "f47ac10b-58cc-4372-a567-0e02b2c3d479",
            "paypa1",
            "adm1n",
            "passw0rd",
            "m0dul3",
            "lIl1IO0o",
            "qwertyuiop",
            "asdfghjkl",
            "zxcvbnm",
            "QWERTYUIOP",
            "aaaaaaaaaaaa",
            "abcabcabcabc",
            "testtesttest",
            "SomethingHellohellohello",
            "abcdef",
            "abcdefghijklmnopqrstuvwxyz",
            "faiwtlwexu",
            "asfgtqwafazfyiur",
            "fbihfqebfq",
            "mnbvcxz",
            "qazwsxedc",
            "vbnmqwer",
            "wjqkvbxz",
            "qzxwqzxw",
        ] {
            assert!(inspect(rejected).is_none(), "`{rejected}` must be rejected");
        }
    }

    #[test]
    fn plausibility_keeps_domain_terms_and_rejects_gibberish() {
        for accepted in ["maximum", "goodbye", "physics", "payload", "workspace"] {
            assert!(
                passes_plausibility(accepted),
                "`{accepted}` must remain plausible"
            );
        }
        for rejected in ["faiwtlwexu", "asfgtqwafazfyiur", "fbihfqebfq"] {
            assert!(
                !passes_plausibility(rejected),
                "`{rejected}` must be implausible"
            );
        }
    }

    #[test]
    fn metadata_records_tokens_and_separator_style() {
        let name = inspect("A-Chassis Tune").expect("compound must pass");
        assert_eq!(name.original, "A-Chassis Tune");
        assert!(name.separated);
        assert_eq!(
            name.tokens,
            vec!["A".to_owned(), "Chassis".to_owned(), "Tune".to_owned()]
        );

        let name = inspect("  MaxHealth  ").expect("trimmed input must pass");
        assert_eq!(name.original, "MaxHealth");
        assert!(!name.separated);

        let name = inspect("my_player").expect("separated input must pass");
        assert!(name.separated);
        assert_eq!(name.tokens, vec!["my".to_owned(), "player".to_owned()]);
    }
}
