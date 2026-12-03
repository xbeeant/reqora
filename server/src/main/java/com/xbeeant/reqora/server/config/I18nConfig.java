package com.xbeeant.reqora.server.config;

import jakarta.servlet.http.HttpServletRequest;
import java.util.List;
import java.util.Locale;
import java.util.ResourceBundle;
import org.springframework.context.MessageSource;
import org.springframework.context.annotation.Bean;
import org.springframework.context.annotation.Configuration;
import org.springframework.context.support.ResourceBundleMessageSource;
import org.springframework.beans.factory.InitializingBean;
import org.springframework.web.servlet.i18n.AcceptHeaderLocaleResolver;

/**
 * Internationalization configuration.
 *
 * <p>The response locale follows the client's {@code Accept-Language} header
 * (e.g. {@code zh-CN, zh} for Chinese, {@code en} for English), falling back
 * to Chinese when the header is absent or unsupported. Messages live in
 * {@code resources/i18n/<module>_zh.properties} (default) and
 * {@code <module>_en.properties}.
 */
@Configuration
public class I18nConfig {

    public static final Locale DEFAULT_LOCALE = Locale.SIMPLIFIED_CHINESE;
    public static final List<Locale> SUPPORTED_LOCALES = List.of(DEFAULT_LOCALE, Locale.ENGLISH);

    /** Module resource basenames registered for message lookup. */
    private static final String[] BASENAMES = {
        "i18n/common", "i18n/auth", "i18n/user", "i18n/organization", "i18n/member",
        "i18n/invitation", "i18n/project", "i18n/workspace", "i18n/role", "i18n/audit",
        "i18n/admin", "i18n/identity", "i18n/docsite", "i18n/config"
    };

    /**
     * Map a locale onto a bundle we actually ship. {@code Accept-Language: *}
     * resolves to an empty locale, which would make ResourceBundle lookup fail
     * (there is no bare {@code i18n/common.properties}) and turn a 401 into a
     * 500 in the security filter chain.
     */
    public static Locale normalize(Locale locale) {
        if (locale == null || locale.getLanguage() == null || locale.getLanguage().isBlank()) {
            return DEFAULT_LOCALE;
        }
        for (Locale supported : SUPPORTED_LOCALES) {
            if (supported.getLanguage().equalsIgnoreCase(locale.getLanguage())) {
                return supported;
            }
        }
        return DEFAULT_LOCALE;
    }

    private static final class NormalizingLocaleResolver extends AcceptHeaderLocaleResolver {
        @Override
        public Locale resolveLocale(HttpServletRequest request) {
            return normalize(super.resolveLocale(request));
        }
    }

    private static final class NormalizingMessageSource extends ResourceBundleMessageSource {
        @Override
        protected ResourceBundle getResourceBundle(String basename, Locale locale) {
            return super.getResourceBundle(basename, normalize(locale));
        }
    }

    @Bean
    public AcceptHeaderLocaleResolver localeResolver() {
        AcceptHeaderLocaleResolver resolver = new NormalizingLocaleResolver();
        resolver.setSupportedLocales(SUPPORTED_LOCALES);
        resolver.setDefaultLocale(DEFAULT_LOCALE);
        return resolver;
    }

    /** Wire the static {@link Messages} helper once both beans exist. */
    @Bean
    public InitializingBean messagesInitializer(MessageSource messageSource, AcceptHeaderLocaleResolver localeResolver) {
        return () -> com.xbeeant.reqora.server.common.Messages.init(messageSource, localeResolver);
    }

    @Bean
    public MessageSource messageSource() {
        ResourceBundleMessageSource source = new NormalizingMessageSource();
        source.setBasenames(BASENAMES);
        source.setDefaultEncoding("UTF-8");
        source.setFallbackToSystemLocale(false);
        source.setUseCodeAsDefaultMessage(true);
        return source;
    }
}
