# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
import unittest
from unittest.mock import patch
import query


class RadioQueryTests(unittest.TestCase):
    def test_popularity_is_clicks_and_trend_is_recent_growth(self):
        self.assertEqual(query.query_parameters(2, 8)['order'], 'clickcount')
        self.assertEqual(query.query_parameters(3, 0)['order'], 'clicktrend')
        self.assertEqual(query.query_parameters(6, 0)['order'], 'name')

    def test_filters_pagination_and_small_bounded_pages(self):
        for code in ('CA', 'ch'):
            with patch.dict(query.os.environ, DESKVIEW_REGION=code):
                self.assertEqual(query.query_parameters(4, 16)['countrycode'], code.upper())
        with patch.dict(query.os.environ, DESKVIEW_REGION=''):
            self.assertNotIn('countrycode', query.query_parameters(4, 16))
        self.assertEqual(query.query_parameters(5, 0, 'jazz')['tag'], 'jazz')
        self.assertEqual(query.query_parameters(1, 0)['limit'], 9)
        for mode, offset, tag in [(9, 0, ''), (2, -1, ''), (5, 0, '../')]:
            with self.assertRaises(ValueError):
                query.query_parameters(mode, offset, tag)

    def test_untrusted_station_rows_cannot_become_arbitrary_playback_uris(self):
        valid=dict(stationuuid='01234567-89ab-cdef-0123-456789abcdef',name='A radio',countrycode='IT',tags='jazz')
        rows=query.normalize([valid,dict(stationuuid='file:///etc/passwd',name='Bad'),dict(stationuuid=valid['stationuuid'],name='')])
        self.assertEqual(len(rows),1)
        self.assertEqual(rows[0]['uri'],'radiobrowser://radio/'+valid['stationuuid'])
        self.assertEqual(rows[0]['detail'],'IT · jazz')
        self.assertEqual(len(query.normalize([valid]*100)),9)


if __name__ == '__main__':
    unittest.main()
