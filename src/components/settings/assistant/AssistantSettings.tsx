import React, { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { listen } from "@tauri-apps/api/event";
import { Import as FileInput, MediaImage as Image } from "iconoir-react";
import { commands, type ChatTurn, type SetupPage } from "@/bindings";
import { SettingsGroup } from "../../ui/SettingsGroup";
import { Button } from "../../ui/Button";
import { Alert } from "../../ui/Alert";
import { ShortcutInput } from "../ShortcutInput";
import { SettingContainer } from "../../ui/SettingContainer";
import { VoiceCommandsButton } from "../VoiceCommandsDialog";
import { AssistantVoiceSettings } from "./AssistantVoiceSettings";
import { AssistantProviderSettings } from "./AssistantProviderSettings";
import { AssistantScreenSettings } from "./AssistantScreenSettings";
import { AssistantAnswerSettings } from "./AssistantAnswerSettings";
import { AppStylesSettings } from "./AppStylesSettings";
import { WebSearchSettings } from "./WebSearchSettings";
import {
  SearchThisButton,
  SearchToggle,
  WebSources,
} from "../../shared/WebSources";
import { useAdminPolicy } from "@/lib/cloudProviders";
import { useSettings } from "../../../hooks/useSettings";
import { useSettingsMode } from "@/hooks/useSettingsMode";
import { PrivilegedChip, PrivilegedToggle } from "../privacy/PrivilegedToggle";
import {
  ASSISTANT_TABS,
  loadTab,
  saveTab,
  tabForKey,
  type AssistantTab,
} from "./assistantTabs";

interface AssistantErrorPayload {
  question: string;
  message: string;
  id?: number;
  key?: string;
  name?: string | null;
  setup?: SetupPage | null;
}

/** Kusema type-to-ask: a question typed here, while its answer streams in. */
interface Typed {
  id: number;
  question: string;
  text: string;
}

export const AssistantSettings: React.FC<{
  onOpenPostProcessing: () => void;
}> = ({ onOpenPostProcessing }) => {
  const { t } = useTranslation();
  const { getSetting } = useSettings();
  // Simple hides screen questions, web search and app styles unless the user
  // has changed them from their defaults (Advanced shows all).
  const { advanced } = useSettingsMode();
  const show = {
    appStyles: advanced || getSetting("app_styles_enabled") === false,
    webSearch: advanced || getSetting("web_search")?.enabled === true,
    screen:
      advanced ||
      getSetting("assistant_screen_provider_id") != null ||
      getSetting("assistant_screen_model") != null ||
      getSetting("assistant_screen_confirm") === false,
  };
  const [messages, setMessages] = useState<ChatTurn[]>([]);
  const [error, setError] = useState<AssistantErrorPayload | null>(null);
  const [draft, setDraft] = useState("");
  const [typed, setTyped] = useState<Typed | null>(null);
  const [insertable, setInsertable] = useState<string[]>([]);
  // Kusema web search: search the web for the next typed question.
  const [searchWeb, setSearchWeb] = useState(false);
  const policy = useAdminPolicy();
  const webAvailable =
    (getSetting("web_search")?.enabled ?? false) && !policy.disable_web_access;
  // "Search the web for this" under an answer that didn't use the web.
  const canSearchAgain = webAvailable && !getSetting("privileged_mode");
  const lastAnswer = messages.length - 1;

  const searchAgain = async (question: string) => {
    if (typed) return;
    setError(null);
    const result = await commands.askTyped(question, true);
    if (result.status === "ok") {
      setTyped({ id: result.data, question, text: "" });
    }
  };
  const bottomRef = useRef<HTMLDivElement>(null);
  const [tab, setTab] = useState<AssistantTab>(loadTab);
  const tabRefs = useRef<
    Partial<Record<AssistantTab, HTMLButtonElement | null>>
  >({});

  const chooseTab = (next: AssistantTab) => {
    setTab(next);
    saveTab(next);
  };

  // Kusema: "Set up" from the pill opens the Settings tab.
  useEffect(() => {
    const follow = (event: Event) =>
      setTab((event as CustomEvent<AssistantTab>).detail);
    window.addEventListener("kusema-assistant-tab", follow);
    return () => window.removeEventListener("kusema-assistant-tab", follow);
  }, []);

  const onTabKey = (ev: React.KeyboardEvent) => {
    const next = tabForKey(tab, ev.key, document.documentElement.dir === "rtl");
    if (!next) return;
    ev.preventDefault();
    chooseTab(next);
    tabRefs.current[next]?.focus();
  };

  const providerId = getSetting("post_process_provider_id") ?? "";
  const hasModel = !!getSetting("post_process_models")?.[providerId];

  // The backend owns the conversation; refetch rather than mirror it.
  const refresh = useCallback(async () => {
    try {
      setMessages(await commands.getAssistantConversation());
      setInsertable(await commands.getInsertableAnswers());
    } catch (e) {
      console.error("Failed to load assistant conversation:", e);
    }
  }, []);

  useEffect(() => {
    refresh();
    const unlistenReply = listen<{ id: number }>("assistant-reply", (event) => {
      setError(null);
      setTyped((current) =>
        current?.id === event.payload.id ? null : current,
      );
      refresh();
    });
    const unlistenError = listen<AssistantErrorPayload>(
      "assistant-error",
      (event) => {
        setError(event.payload);
        setTyped((current) =>
          current?.id === event.payload.id ? null : current,
        );
      },
    );
    const unlistenStream = listen<{ id: number; text: string }>(
      "assistant-stream",
      (event) =>
        setTyped((current) =>
          current?.id === event.payload.id
            ? { ...current, text: current.text + event.payload.text }
            : current,
        ),
    );
    const unlistenEnded = listen<number>("assistant-ended", (event) =>
      setTyped((current) => (current?.id === event.payload ? null : current)),
    );
    return () => {
      unlistenReply.then((fn) => fn());
      unlistenError.then((fn) => fn());
      unlistenStream.then((fn) => fn());
      unlistenEnded.then((fn) => fn());
    };
  }, [refresh]);

  // The newest message stays in view, including on coming back to this tab.
  useEffect(() => {
    if (tab === "conversation")
      bottomRef.current?.scrollIntoView({ block: "end" });
  }, [messages, error, tab, typed]);

  const askTyped = async () => {
    const question = draft.trim();
    if (!question || typed) return;
    setError(null);
    const result = await commands.askTyped(question, webAvailable && searchWeb);
    if (result.status === "ok") {
      setTyped({ id: result.data, question, text: "" });
      setDraft("");
      setSearchWeb(false);
    }
  };

  const onDraftKey = (event: React.KeyboardEvent) => {
    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      void askTyped();
    }
  };

  const handleNewConversation = async () => {
    try {
      await commands.clearAssistantConversation();
      setMessages([]);
      setError(null);
    } catch (e) {
      console.error("Failed to clear assistant conversation:", e);
    }
  };

  return (
    <div className="max-w-3xl w-full mx-auto">
      <div className="mb-4 flex flex-wrap items-center justify-between gap-3">
        <div
          role="tablist"
          aria-label={t("settings.assistant.tabs.label")}
          className="flex gap-1"
          onKeyDown={onTabKey}
        >
          {ASSISTANT_TABS.map((name) => (
            <button
              key={name}
              ref={(el) => {
                tabRefs.current[name] = el;
              }}
              type="button"
              role="tab"
              id={`assistant-tab-${name}`}
              aria-selected={tab === name}
              aria-controls={`assistant-panel-${name}`}
              // One stop for Tab; the arrow keys move between tabs.
              tabIndex={tab === name ? 0 : -1}
              onClick={() => chooseTab(name)}
              className={`cursor-pointer rounded-lg px-3 py-1.5 text-sm font-medium transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-accent ${
                tab === name
                  ? "bg-selected text-text"
                  : "text-ink-2 hover:bg-hover hover:text-text"
              }`}
            >
              {t(`settings.assistant.tabs.${name}`)}
            </button>
          ))}
        </div>
        {getSetting("privileged_mode") && <PrivilegedChip />}
      </div>

      {tab === "settings" && (
        <div
          role="tabpanel"
          id="assistant-panel-settings"
          aria-labelledby="assistant-tab-settings"
          className="space-y-6 focus:outline-none"
        >
          <SettingsGroup
            title={t("settings.assistant.title")}
            description={t("settings.assistant.description")}
          >
            <ShortcutInput shortcutId="assistant" grouped={true} />
            <PrivilegedToggle />
            <SettingContainer
              title={t("settings.voiceEdit.title")}
              description={t("settings.voiceEdit.description")}
              descriptionMode="tooltip"
              grouped={true}
            >
              <VoiceCommandsButton />
            </SettingContainer>
          </SettingsGroup>

          <AssistantProviderSettings
            onOpenPostProcessing={onOpenPostProcessing}
          />

          <AssistantAnswerSettings />

          {show.appStyles && <AppStylesSettings />}

          {show.webSearch && <WebSearchSettings />}

          {show.screen && <AssistantScreenSettings />}

          <AssistantVoiceSettings details={advanced} />
        </div>
      )}

      {tab === "conversation" && (
        <div
          role="tabpanel"
          id="assistant-panel-conversation"
          aria-labelledby="assistant-tab-conversation"
          className="flex min-h-[420px] flex-col"
        >
          {/* Stays in reach however long the conversation gets. */}
          <div className="sticky top-0 z-10 flex justify-end bg-background py-2">
            <Button
              variant="secondary"
              size="sm"
              onClick={handleNewConversation}
              disabled={messages.length === 0 && !error}
            >
              {t("settings.assistant.conversation.new")}
            </Button>
          </div>
          <div
            role="log"
            aria-label={t("settings.assistant.tabs.conversation")}
            className="flex flex-1 flex-col gap-3 py-2"
          >
            {messages.length === 0 && !error && (
              <div className="flex flex-col items-center gap-3 py-6">
                <p className="m-0 text-sm text-ink-2 text-center">
                  {t(
                    hasModel
                      ? "settings.assistant.conversation.empty"
                      : "settings.assistant.conversation.noProvider",
                  )}
                </p>
                {!hasModel && (
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => chooseTab("settings")}
                  >
                    {t("settings.assistant.conversation.openSettings")}
                  </Button>
                )}
              </div>
            )}
            {messages.map((message, index) => (
              <div
                key={index}
                className={`flex ${message.role === "user" ? "justify-end" : "justify-start"}`}
              >
                <div
                  className={`max-w-[80%] rounded-lg px-3 py-2 text-sm whitespace-pre-wrap select-text ${
                    message.role === "user"
                      ? "bg-selected"
                      : "bg-wash border border-line"
                  }`}
                >
                  {message.screenshot && (
                    <span className="mb-1 flex items-center gap-1 text-xs text-ink-2">
                      <Image className="h-3.5 w-3.5" />
                      {t("settings.assistant.conversation.screenshot")}
                    </span>
                  )}
                  {message.content}
                  {message.role === "assistant" && (
                    <WebSources sources={message.sources ?? []} />
                  )}
                  {message.role === "assistant" &&
                    index === lastAnswer &&
                    canSearchAgain &&
                    !message.searched &&
                    messages[index - 1]?.role === "user" && (
                      <SearchThisButton
                        disabled={!!typed}
                        onClick={() =>
                          void searchAgain(messages[index - 1].content)
                        }
                      />
                    )}
                  {message.role === "assistant" &&
                    insertable.includes(message.content) && (
                      <button
                        type="button"
                        onClick={() =>
                          void commands.insertAssistantAnswer(message.content)
                        }
                        className="mt-2 flex items-center gap-1 text-xs text-ink-2 hover:text-text focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary rounded"
                      >
                        <FileInput className="h-3.5 w-3.5" />
                        {t("settings.assistant.conversation.insert")}
                      </button>
                    )}
                </div>
              </div>
            ))}
            {typed && (
              <>
                <div className="flex justify-end">
                  <div className="max-w-[80%] rounded-lg px-3 py-2 text-sm whitespace-pre-wrap select-text bg-selected">
                    {typed.question}
                  </div>
                </div>
                <div className="flex justify-start">
                  <div
                    aria-live="polite"
                    className="max-w-[80%] rounded-lg px-3 py-2 text-sm whitespace-pre-wrap select-text bg-wash border border-line"
                  >
                    {typed.text || t("askBox.thinking")}
                  </div>
                </div>
              </>
            )}
            {error && (
              <>
                <div className="flex justify-end">
                  <div className="max-w-[80%] rounded-lg px-3 py-2 text-sm whitespace-pre-wrap select-text bg-selected">
                    {error.question}
                  </div>
                </div>
                <Alert variant="error">
                  {error.key
                    ? t(error.key, { name: error.name ?? "" })
                    : error.message}
                  {error.setup === "assistant" && (
                    <Button
                      variant="secondary"
                      size="sm"
                      className="ms-2"
                      onClick={() => chooseTab("settings")}
                    >
                      {t("overlay.setUp")}
                    </Button>
                  )}
                  {error.setup === "privacy" && (
                    <Button
                      variant="secondary"
                      size="sm"
                      className="ms-2"
                      onClick={() => void commands.openSetupPage("privacy")}
                    >
                      {t("overlay.setUp")}
                    </Button>
                  )}
                </Alert>
              </>
            )}
            <div ref={bottomRef} />
          </div>
          {/* Kusema type-to-ask: stays in reach at the bottom. */}
          <div className="sticky bottom-0 z-10 flex items-end gap-2 bg-background py-2">
            {webAvailable && (
              <SearchToggle
                on={searchWeb}
                onChange={setSearchWeb}
                disabled={!hasModel || !!typed}
              />
            )}
            <textarea
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              onKeyDown={onDraftKey}
              rows={Math.min(4, Math.max(1, draft.split("\n").length))}
              placeholder={t("settings.assistant.conversation.typePlaceholder")}
              aria-label={t("settings.assistant.conversation.typePlaceholder")}
              disabled={!hasModel}
              className="min-h-9 flex-1 resize-none rounded-lg border border-line-strong bg-surface px-3 py-2 text-sm focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary disabled:opacity-50"
            />
            {typed ? (
              <Button
                variant="secondary"
                size="sm"
                onClick={() => {
                  void commands.cancelTypedQuestion(typed.id);
                  setTyped(null);
                }}
              >
                {t("askBox.stop")}
              </Button>
            ) : (
              <Button
                variant="primary"
                size="sm"
                onClick={() => void askTyped()}
                disabled={!draft.trim() || !hasModel}
              >
                {t("askBox.ask")}
              </Button>
            )}
          </div>
        </div>
      )}
    </div>
  );
};
