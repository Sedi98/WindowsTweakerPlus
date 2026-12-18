use super::debloat::DebloatPage;
use super::prefs::Prefs;
use super::settings::{LanguageChosen, SettingsPage};
use super::system::SystemPage;
use super::tweaks::TweaksPage;
use super::widgets::page_tint;
use crate::core::catalog::Scope;
use crate::i18n::{self, t};
use gpui_kit::component::sidebar::{Sidebar, SidebarMenu, SidebarMenuItem};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, IconName, TitleBar, WindowExt as _};
use gpui_kit::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    System,
    Tweaks,
    Network,
    Debloat,
    Settings,
}

impl Page {
    const ALL: [Page; 5] = [
        Page::System,
        Page::Tweaks,
        Page::Network,
        Page::Debloat,
        Page::Settings,
    ];

    /// Stable name used by the `--page=` dev flag and as the sidebar item id.
    fn slug(self) -> &'static str {
        match self {
            Page::System => "system",
            Page::Tweaks => "tweaks",
            Page::Network => "network",
            Page::Debloat => "debloat",
            Page::Settings => "settings",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Page::System => t("nav.system"),
            Page::Tweaks => t("nav.tweaks"),
            Page::Network => t("nav.network"),
            Page::Debloat => t("nav.debloat"),
            Page::Settings => t("nav.settings"),
        }
    }

    fn icon(self) -> IconName {
        match self {
            Page::System => IconName::Cpu,
            Page::Tweaks => IconName::Settings2,
            Page::Network => IconName::Globe,
            Page::Debloat => IconName::Delete,
            Page::Settings => IconName::Settings,
        }
    }
}

/// Window root: icon rail on the left, the active page on the right.
pub struct Shell {
    page: Page,
    system: Entity<SystemPage>,
    tweaks: Entity<TweaksPage>,
    network: Entity<TweaksPage>,
    debloat: Entity<DebloatPage>,
    prefs: Entity<Prefs>,
    settings: Entity<SettingsPage>,
    _subscription: Subscription,
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let page = std::env::args()
            .find_map(|a| a.strip_prefix("--page=").map(str::to_lowercase))
            .and_then(|name| Page::ALL.into_iter().find(|p| p.slug() == name))
            .unwrap_or(Page::System);
        let prefs = cx.new(|_| Prefs::new());
        let (settings, subscription) = Self::build_settings(&prefs, window, cx);
        Self {
            page,
            system: cx.new(SystemPage::new),
            tweaks: cx.new(|cx| TweaksPage::new(Scope::General, prefs.clone(), window, cx)),
            network: cx.new(|cx| TweaksPage::new(Scope::Network, prefs.clone(), window, cx)),
            debloat: cx.new(|cx| DebloatPage::new(prefs.clone(), window, cx)),
            prefs,
            settings,
            _subscription: subscription,
        }
    }

    fn build_settings(
        prefs: &Entity<Prefs>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<SettingsPage>, Subscription) {
        let settings = cx.new(|cx| SettingsPage::new(prefs.clone(), window, cx));
        let subscription = cx.subscribe_in(
            &settings,
            window,
            |this, _, event: &LanguageChosen, window, cx| this.change_language(event.0, window, cx),
        );
        (settings, subscription)
    }

    /// Switches the interface language. The Tweaks and Debloat pages hold localized picker state, so
    /// they are rebuilt (their pending selection is dropped); a running apply / removal blocks the switch.
    fn change_language(&mut self, lang: i18n::Lang, window: &mut Window, cx: &mut Context<Self>) {
        if self.tweaks.read(cx).busy || self.network.read(cx).busy || self.debloat.read(cx).busy() {
            window.push_notification(t("settings.busy"), cx);
            self.settings.update(cx, |s, cx| s.sync(window, cx));
            return;
        }
        i18n::choose(lang);
        let prefs = self.prefs.clone();
        self.tweaks = cx.new(|cx| TweaksPage::new(Scope::General, prefs.clone(), window, cx));
        self.network = cx.new(|cx| TweaksPage::new(Scope::Network, prefs.clone(), window, cx));
        self.debloat = cx.new(|cx| DebloatPage::new(prefs.clone(), window, cx));
        // Settings holds pickers with localized labels, so it is rebuilt too.
        (self.settings, self._subscription) = Self::build_settings(&prefs, window, cx);
        self.system.update(cx, |s, cx| s.relocalize(cx));
        cx.notify();
    }
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let items = Page::ALL.map(|page| {
            SidebarMenuItem::new(page.label())
                .id(page.slug())
                .icon(page.icon())
                .active(self.page == page)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.page = page;
                    cx.notify();
                }))
        });
        let rail = Sidebar::<SidebarMenu>::new("nav")
            .collapsed(true)
            .child(SidebarMenu::new().children(items));

        let content = match self.page {
            Page::System => self.system.clone().into_any_element(),
            Page::Tweaks => self.tweaks.clone().into_any_element(),
            Page::Network => self.network.clone().into_any_element(),
            Page::Debloat => self.debloat.clone().into_any_element(),
            Page::Settings => self.settings.clone().into_any_element(),
        };

        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(TitleBar::new().child("Windows Tweaker Plus"))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(rail)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .bg(page_tint(cx))
                            .child(content),
                    ),
            )
    }
}
