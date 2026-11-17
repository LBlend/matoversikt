-- Official consumer price index (KPI) from Statistics Norway, table 14700 (2025=100).
-- Downloaded by the server when SSB_ENABLED=true; only public statistics, nothing is sent.

CREATE TABLE official_cpi_groups (
    code     TEXT PRIMARY KEY,           -- COICOP code as used by SSB, e.g. '01.1.4.5'
    label_nb TEXT NOT NULL,
    label_en TEXT NOT NULL
);

CREATE TABLE official_cpi (
    code  TEXT NOT NULL REFERENCES official_cpi_groups (code) ON DELETE CASCADE,
    month DATE NOT NULL,                 -- first day of the month
    value NUMERIC(8, 2) NOT NULL,
    PRIMARY KEY (code, month)
);

-- Which SSB group a tag corresponds to. Tags without a code use their nearest ancestor's.
ALTER TABLE tags ADD COLUMN ssb_code TEXT;

UPDATE tags AS t SET ssb_code = m.code FROM (VALUES
    ('dairy', '01.1.4'),
    ('cheese', '01.1.4.5'),
    ('yoghurt', '01.1.4.6'),
    ('cream', '01.1.4.3'),
    ('butter-margarine', '01.1.5'),
    ('eggs', '01.1.4.8'),
    ('meat', '01.1.2'),
    ('beef', '01.1.2.2_1'),
    ('pork', '01.1.2.2_2'),
    ('lamb', '01.1.2.2_3'),
    ('poultry', '01.1.2.2_4'),
    ('sausages', '01.1.2.5_4'),
    ('cold-cuts', '01.1.2.3_3'),
    ('fish-seafood', '01.1.3'),
    ('fish', '01.1.3.1'),
    ('shellfish', '01.1.3.4'),
    ('fruit', '01.1.6'),
    ('berries', '01.1.6.4'),
    ('vegetables', '01.1.7'),
    ('potatoes', '01.1.7.5'),
    ('bakery', '01.1.1.3'),
    ('bread', '01.1.1.3_1'),
    ('crispbread', '01.1.1.3_7'),
    ('cakes-pastries', '01.1.1.3_5'),
    ('jam', '01.1.8.3_1'),
    ('pasta', '01.1.1.5'),
    ('rice-grains', '01.1.1.1'),
    ('flour-baking', '01.1.1.2'),
    ('cereal', '01.1.1.4'),
    ('spices', '01.1.9.4'),
    ('sauces', '01.1.9.3'),
    ('oil-vinegar', '01.1.5.1'),
    ('sugar', '01.1.8.1'),
    ('frozen-pizza', '01.1.9.1_4'),
    ('ice-cream', '01.1.8.6'),
    ('frozen-vegetables', '01.1.7.8'),
    ('ready-meals', '01.1.9.1'),
    ('snacks-sweets', '01.1.8'),
    ('chips', '01.1.7.9_1'),
    ('candy', '01.1.8.9'),
    ('chocolate', '01.1.8.5'),
    ('nuts', '01.1.6.8'),
    ('beverages', '01.2'),
    ('soft-drinks', '01.2.6'),
    ('juice', '01.2.1'),
    ('water', '01.2.5'),
    ('coffee', '01.2.2'),
    ('tea', '01.2.3'),
    ('beer', '02.1.3')
) AS m (slug, code)
WHERE t.slug = m.slug;
