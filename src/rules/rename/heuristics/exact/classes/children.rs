//! Closed `(Receiver, SingletonClass)` child lookups for
//! `FindFirstChildOfClass` and `FindFirstChildWhichIsA`.

use crate::nodes::Expression;

use super::super::super::support::{first_string_argument, method_call_parts, unwrap_expression};
use super::super::super::tracker::KnownInstance;
use super::super::super::{plain, CandidateMatch, MatchContext, NameKind};

const CHILD_CLASS_METHODS: &[&str] = &["FindFirstChildOfClass", "FindFirstChildWhichIsA"];

#[derive(Clone, Copy)]
enum Receiver {
    Service(&'static str),
    Class(&'static str),
}

impl Receiver {
    fn matches(self, instance: &KnownInstance) -> bool {
        match self {
            Self::Service(service) => instance.is_service(service),
            Self::Class(class) => instance.is_class(class),
        }
    }
}

struct SingletonChildren {
    receiver: Receiver,
    classes: &'static [&'static str],
}

const SINGLETON_CHILDREN: &[SingletonChildren] = &[
    SingletonChildren {
        receiver: Receiver::Class("Model"),
        classes: &["Humanoid", "Animator", "Shirt", "Pants"],
    },
    SingletonChildren {
        receiver: Receiver::Class("Humanoid"),
        classes: &["Animator"],
    },
    SingletonChildren {
        receiver: Receiver::Class("Player"),
        classes: &["PlayerGui", "Backpack"],
    },
    SingletonChildren {
        receiver: Receiver::Service("Players"),
        classes: &["Player"],
    },
    SingletonChildren {
        receiver: Receiver::Class("Workspace"),
        classes: &["Terrain", "Camera"],
    },
    SingletonChildren {
        receiver: Receiver::Class("Terrain"),
        classes: &["Clouds"],
    },
    SingletonChildren {
        receiver: Receiver::Service("Lighting"),
        classes: &[
            "Atmosphere",
            "Sky",
            "Clouds",
            "BloomEffect",
            "BlurEffect",
            "ColorCorrectionEffect",
            "DepthOfFieldEffect",
            "SunRaysEffect",
        ],
    },
    SingletonChildren {
        receiver: Receiver::Service("StarterPlayer"),
        classes: &["StarterPlayerScripts", "StarterCharacterScripts"],
    },
    SingletonChildren {
        receiver: Receiver::Service("TextChatService"),
        classes: &["ChatInputBarConfiguration", "ChatWindowConfiguration"],
    },
];

pub(super) fn match_expression(
    context: &MatchContext<'_, '_>,
    expression: &Expression,
) -> Option<CandidateMatch> {
    let Expression::Call(call) = unwrap_expression(expression) else {
        return None;
    };
    let (method, prefix) = method_call_parts(call)?;
    if !CHILD_CLASS_METHODS.contains(&method.get_name().as_str()) {
        return None;
    }
    let receiver = context.tracker.infer_prefix(prefix)?;
    let class = first_string_argument(call)?;
    SINGLETON_CHILDREN.iter().find_map(|spec| {
        if spec.receiver.matches(&receiver) && spec.classes.contains(&class.as_str()) {
            Some(plain(class.clone(), NameKind::Default))
        } else {
            None
        }
    })
}
