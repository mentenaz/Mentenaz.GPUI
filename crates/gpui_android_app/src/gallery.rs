//! A phone-sized shell around the component stories.

use gpui::{App, Context, Entity, Window, div, prelude::*, px};
use gpui_component::{
    ActiveTheme as _, Root, button::Button, h_flex, scroll::ScrollableElement as _, v_flex,
};
use gpui_component_story::*;

struct Entry {
    title: fn() -> &'static str,
    open: fn(&mut Window, &mut App) -> Entity<StoryContainer>,
}

macro_rules! entries {
    ($($story:ty),* $(,)?) => {
        &[$(Entry {
            title: <$story as Story>::title,
            open: StoryContainer::panel::<$story>,
        }),*]
    };
}

const ENTRIES: &[Entry] = entries![
    WelcomeStory,
    AccordionStory,
    AlertStory,
    AlertDialogStory,
    AvatarStory,
    BadgeStory,
    BreadcrumbStory,
    ButtonStory,
    CalendarStory,
    ChartStory,
    CheckboxStory,
    ClipboardStory,
    CollapsibleStory,
    ColorPickerStory,
    ComboboxStory,
    CommandStory,
    DataTableStory,
    DatePickerStory,
    DescriptionListStory,
    DialogStory,
    DropdownButtonStory,
    EditorStory,
    FormStory,
    GroupBoxStory,
    HoverCardStory,
    IconStory,
    ImageStory,
    InputStory,
    KbdStory,
    LabelStory,
    ListStory,
    MenuStory,
    NativeMenuStory,
    NotificationStory,
    NumberInputStory,
    OtpInputStory,
    PaginationStory,
    PopoverStory,
    ProgressStory,
    RadioStory,
    RatingStory,
    ResizableStory,
    ScrollbarStory,
    SelectStory,
    SeparatorStory,
    SettingsStory,
    SheetStory,
    SidebarStory,
    SkeletonStory,
    SliderStory,
    SpinnerStory,
    StatusBarStory,
    StepperStory,
    SwitchStory,
    TableStory,
    TabsStory,
    TagStory,
    TextareaStory,
    ThemeColorsStory,
    ToggleStory,
    TooltipStory,
    TreeStory,
    VirtualListStory,
];

pub struct Gallery {
    current: Option<(usize, Entity<StoryContainer>)>,
}

impl Gallery {
    pub fn new(initial: Option<usize>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self { current: None };
        if let Some(index) = initial {
            this.open(index, window, cx);
        }
        this
    }

    fn open(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = ENTRIES.get(index) else {
            return;
        };
        log::info!(
            "STORY opening {index}/{} {}",
            ENTRIES.len(),
            (entry.title)()
        );
        self.current = Some((index, (entry.open)(window, cx)));
        cx.notify();
    }

    fn list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .overflow_y_scrollbar()
            .children(ENTRIES.iter().enumerate().map(|(index, entry)| {
                div()
                    .id(index)
                    .w_full()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .active(|style| style.bg(cx.theme().muted))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open(index, window, cx);
                    }))
                    .child((entry.title)())
            }))
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = match &self.current {
            Some((index, _)) => (ENTRIES[*index].title)(),
            None => "Components",
        };

        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                h_flex()
                    .h(px(48.))
                    .flex_shrink_0()
                    .px_3()
                    .gap_3()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .when(self.current.is_some(), |this| {
                        this.child(Button::new("back").label("Back").on_click(cx.listener(
                            |this, _, _, cx| {
                                this.current = None;
                                cx.notify();
                            },
                        )))
                    })
                    .child(title),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .map(|this| match &self.current {
                        Some((_, story)) => this.child(story.clone()),
                        None => this.child(self.list(cx)),
                    }),
            )
            .children(Root::render_sheet_layer(window, cx))
            .children(Root::render_dialog_layer(window, cx))
            .children(Root::render_notification_layer(window, cx))
    }
}
